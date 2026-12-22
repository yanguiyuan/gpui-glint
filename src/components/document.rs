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
#[derive(Clone, Copy)]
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
        match lang.trim().to_ascii_lowercase().as_str() {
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
        }
    }
    /// Read-only, content-sized Markdown for chat messages and other host scroll views.
    /// Hides document chrome and leaves scrolling to the parent.
    pub fn embedded_preview(mut self) -> Self {
        self.embedded_preview = true;
        self.preview = true;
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
                    if self.blocks[i].kind() == DocumentBlockKind::List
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
            self.ensure_views(cx);
            self.activate(id, cx);
            self.changed(cx);
        }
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
                .block_editing(!code && !table_mode && self.source_mode != Some(id))
        });
        let sub = cx.subscribe(&editor, move |this, _, event, cx| {
            this.source_event(id, event, cx)
        });
        let mut view = BlockView {
            mode: (code, table_mode),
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
                let leaves = block_leaves(&self.blocks[i].markdown);
                let range = leaves
                    .get(leaf_index)
                    .map(|leaf| leaf.range.clone())
                    .unwrap_or(0..0);
                if self.edit_group != Some(id) {
                    self.remember();
                    self.edit_group = Some(id);
                }
                let prefix = &self.blocks[i].markdown[..range.start];
                let line_prefix = prefix.rsplit('\n').next().unwrap_or("");
                let quote_prefix = line_prefix
                    .chars()
                    .take_while(|c| *c == '>' || c.is_whitespace())
                    .collect::<String>();
                let value = if quote_prefix.contains('>') {
                    value.replace('\n', &format!("\n{quote_prefix}"))
                } else {
                    value.to_string()
                };
                self.blocks[i].markdown.replace_range(range, &value);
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
                let (prefix, suffix) = match block_leaves(&self.blocks[i].markdown).get(leaf_index)
                {
                    Some(leaf) => (
                        self.blocks[i].markdown[..leaf.range.start].to_owned(),
                        self.blocks[i].markdown[leaf.range.end..].to_owned(),
                    ),
                    None => (String::new(), String::new()),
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
impl DocumentEditor {
    fn text_editors(&self) -> Vec<TextEditor> {
        let mut editors = Vec::new();
        for block in &self.blocks {
            let Some(view) = self.views.get(&block.id) else {
                continue;
            };
            if view.mode.1 {
                editors.extend(view.cell_editors.iter().enumerate().map(|(index, editor)| {
                    TextEditor {
                        block: block.id,
                        part: TextPart::Cell(index),
                        editor: editor.clone(),
                    }
                }));
            } else if self.source_mode == Some(block.id) || view.mode.0 {
                editors.push(TextEditor {
                    block: block.id,
                    part: if view.mode.0 {
                        TextPart::Code
                    } else {
                        TextPart::Source
                    },
                    editor: view.source.clone(),
                });
            } else {
                editors.extend(
                    view.inline
                        .iter()
                        .enumerate()
                        .map(|(index, editor)| TextEditor {
                            block: block.id,
                            part: TextPart::Inline(index),
                            editor: editor.clone(),
                        }),
                );
            }
        }
        editors
    }
    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection.take().is_none() {
            return;
        }
        for target in self.text_editors() {
            target
                .editor
                .update(cx, |editor, cx| editor.set_document_selection(None, cx));
        }
        cx.notify();
    }
    fn start_selection(
        &mut self,
        editor_id: gpui::EntityId,
        offset: usize,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        if self.preview {
            return;
        }
        let Some(target) = self
            .text_editors()
            .into_iter()
            .find(|target| target.editor.entity_id() == editor_id)
        else {
            return;
        };
        let point = TextPoint {
            block: target.block,
            part: target.part,
            offset,
        };
        let anchor = if extend {
            self.selection.map(|s| s.anchor).unwrap_or(point)
        } else {
            point
        };
        self.clear_selection(cx);
        self.selection = Some(DocumentSelection {
            anchor,
            head: point,
            dragging: true,
        });
        self.paint_selection(cx);
    }
    fn ordered_selection(&self) -> Option<(TextPoint, TextPoint)> {
        let selection = self.selection?;
        if selection.anchor.block == selection.head.block
            && selection.anchor.part == selection.head.part
        {
            return None;
        }
        let editors = self.text_editors();
        let anchor = editors.iter().position(|e| e.matches(selection.anchor))?;
        let head = editors.iter().position(|e| e.matches(selection.head))?;
        Some(if anchor < head {
            (selection.anchor, selection.head)
        } else {
            (selection.head, selection.anchor)
        })
    }
    fn paint_selection(&self, cx: &mut Context<Self>) {
        let editors = self.text_editors();
        let ordered = self.ordered_selection();
        let bounds = ordered.and_then(|(start, end)| {
            Some((
                editors.iter().position(|e| e.matches(start))?,
                editors.iter().position(|e| e.matches(end))?,
                start,
                end,
            ))
        });
        for (index, target) in editors.iter().enumerate() {
            let range = bounds.and_then(|(first, last, start, end)| {
                (first..=last).contains(&index).then(|| {
                    let length = target.editor.read(cx).content().len();
                    (if index == first {
                        start.offset.min(length)
                    } else {
                        0
                    })..(if index == last {
                        end.offset.min(length)
                    } else {
                        length
                    })
                })
            });
            target
                .editor
                .update(cx, |editor, cx| editor.set_document_selection(range, cx));
        }
    }
    fn selection_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview || !self.selection.is_some_and(|s| s.dragging) {
            return;
        }
        let hit =
            self.text_editors()
                .into_iter()
                .filter(|target| self.rendered_blocks.contains(&target.block))
                .filter_map(|target| {
                    target.editor.read(cx).mouse_text_hit(event.position).map(
                        |(distance, offset)| {
                            (
                                distance,
                                TextPoint {
                                    block: target.block,
                                    part: target.part,
                                    offset,
                                },
                            )
                        },
                    )
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, point)) = hit else { return };
        if let Some(selection) = &mut self.selection {
            selection.head = point;
        }
        self.paint_selection(cx);
        if self.ordered_selection().is_some() {
            window.focus(&self.focus, cx);
            self.close_commands(cx);
        } else if let Some(target) = self.text_editors().iter().find(|t| t.matches(point)) {
            window.focus(&target.editor.focus_handle(cx), cx);
        }
        cx.notify();
    }
    fn selection_up(
        &mut self,
        _: &gpui::MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(selection) = &mut self.selection {
            selection.dragging = false;
        }
        if self.ordered_selection().is_some() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }
    fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview {
            return;
        }
        let Some((start, end)) = self.ordered_selection() else {
            return;
        };
        let Some((blocks, caret)) = delete_text_selection(&self.blocks, start, end) else {
            return;
        };
        self.remember();
        self.clear_selection(cx);
        self.blocks = blocks;
        self.views.clear();
        self.menu = None;
        self.slash = None;
        self.ensure_views(cx);
        if let Some(point) = caret {
            self.active = Some(point.block);
            if let Some(target) = self
                .text_editors()
                .into_iter()
                .find(|target| target.matches(point))
            {
                target.editor.update(cx, |editor, cx| {
                    editor.set_cursor_position(point.offset, cx)
                });
                self.pending_focus = None;
                self.pending_leaf = None;
                self.focus_root = false;
                window.focus(&target.editor.focus_handle(cx), cx);
            }
        } else {
            self.active = None;
            self.focus_root = true;
        }
        self.changed(cx);
    }
    fn selection_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ordered_selection().is_none() {
            return;
        }
        if matches!(event.keystroke.key.as_str(), "backspace" | "delete") {
            self.delete_selection(window, cx);
            cx.stop_propagation();
        } else if event.keystroke.modifiers.platform
            && matches!(event.keystroke.key.as_str(), "c" | "x")
        {
            let (start, end) = self.ordered_selection().unwrap();
            let editors = self.text_editors();
            let first = editors.iter().position(|e| e.matches(start)).unwrap();
            let last = editors.iter().position(|e| e.matches(end)).unwrap();
            let text = editors[first..=last]
                .iter()
                .enumerate()
                .map(|(index, target)| {
                    let content = target.editor.read(cx).content();
                    let a = if index == 0 { start.offset } else { 0 };
                    let b = if index == last - first {
                        end.offset
                    } else {
                        content.len()
                    };
                    content.get(a..b).unwrap_or("").to_owned()
                })
                .collect::<Vec<_>>()
                .join("\n");
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            if event.keystroke.key == "x" {
                self.delete_selection(window, cx);
            }
            cx.stop_propagation();
        } else if event.keystroke.key == "escape" {
            let head = self.selection.unwrap().head;
            self.clear_selection(cx);
            if let Some(target) = self
                .text_editors()
                .into_iter()
                .find(|target| target.matches(head))
            {
                target
                    .editor
                    .update(cx, |editor, cx| editor.set_cursor_position(head.offset, cx));
                window.focus(&target.editor.focus_handle(cx), cx);
            }
            cx.stop_propagation();
        }
    }
    /// Empty items become paragraph blocks; other items join the previous leaf.
    fn join_list_item(&mut self, id: u64, leaf_index: usize, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.index(id) else {
            return false;
        };
        let markdown = self.blocks[i].markdown.clone();
        let leaves = block_leaves(&markdown);
        let Some(leaf) = leaves.get(leaf_index) else {
            return false;
        };
        let Some((line_start, _)) = list_item_line(&markdown, leaf.range.start) else {
            return false;
        };
        if let Some((before, after)) = empty_item_paragraph(&markdown, leaf_index) {
            self.remember();
            let mut replacement = Vec::new();
            if !before.is_empty() {
                replacement.push(DocumentBlock {
                    id: self.next_id,
                    markdown: before,
                });
                self.next_id += 1;
            }
            replacement.push(DocumentBlock {
                id,
                markdown: String::new(),
            });
            if !after.is_empty() {
                replacement.push(DocumentBlock {
                    id: self.next_id,
                    markdown: after,
                });
                self.next_id += 1;
            }
            self.blocks.splice(i..=i, replacement);
            self.views.remove(&id);
            self.ensure_views(cx);
            self.activate(id, cx);
            self.changed(cx);
            return true;
        }
        if line_start == 0 || leaf_index == 0 {
            return false;
        }
        let previous = &leaves[leaf_index - 1];
        // Only join adjacent simple items. Preserve multiline/nested structure.
        if markdown[previous.range.end..line_start].trim() != "" {
            return true;
        }
        let focus = leaf_index - 1;
        let cursor = rich_text::RichText::parse(&previous.source).text.len();
        self.remember();
        self.blocks[i]
            .markdown
            .replace_range(previous.range.end..leaf.range.start, "");
        self.views.remove(&id);
        self.ensure_views(cx);
        self.active = Some(id);
        self.pending_focus = Some(id);
        self.pending_leaf = Some(focus);
        if let Some(editor) = self.views.get(&id).and_then(|view| view.inline.get(focus)) {
            editor.update(cx, |editor, cx| editor.set_cursor_position(cursor, cx));
        }
        self.changed(cx);
        true
    }
    /// Flip the Nth `- [ ]` / `- [x]` marker of a block between checked states.
    fn toggle_task(&mut self, id: u64, index: usize, cx: &mut Context<Self>) {
        let Some(i) = self.index(id) else { return };
        let Some(mark) = find_task_mark(&self.blocks[i].markdown, index) else {
            return;
        };
        self.remember();
        let next = &mut self.blocks[i].markdown;
        next.replace_range(
            mark..mark + 1,
            if &next[mark..mark + 1] == " " {
                "x"
            } else {
                " "
            },
        );
        self.changed(cx);
    }
    fn task_control(
        &self,
        id: Option<u64>,
        done: bool,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let control = checkbox_control_themed(done, false, self.theme).mt(px(4.));
        if let Some(id) = id {
            control
                .id(SharedString::from(format!("document-task-{id}-{index}")))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_task(id, index, cx)))
                .into_any_element()
        } else {
            control.into_any_element()
        }
    }
    fn rich(&self, nodes: &[Node], cx: &mut Context<Self>) -> gpui::AnyElement {
        self.rich_leaf(nodes, false, cx)
    }
    fn highlighted_text(&self, text: impl Into<SharedString>) -> StyledText {
        let text = text.into();
        let highlights = super::search_highlight::apply_styles(
            &text,
            vec![(0..text.len(), HighlightStyle::default())],
            &self.search_query,
            self.theme.is_dark(),
        );
        StyledText::new(text).with_highlights(highlights)
    }
    fn rich_leaf(
        &self,
        nodes: &[Node],
        empty_item: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // Task markers are drawn by the enclosing list's marker column.
        let task = matches!(nodes.first(), Some(Node::Task(_)));
        let nodes = if task { &nodes[1..] } else { nodes };
        if let Some(id) = self.rendering_block
            && !self.render_static_rich.get()
            && self.source_mode != Some(id)
            && let Some(view) = self.views.get(&id)
        {
            let index = self.leaf_cursor.get();
            if let Some(editor) = view.inline.get(index) {
                if nodes.is_empty() && !task && !empty_item {
                    return div().into_any_element();
                }
                self.leaf_cursor.set(index + 1);
                if (self.preview || self.active != Some(id)) && nodes_contain_math(nodes) {
                    // Render inline `$...$` formulas through the static `inline()` path
                    // so `format_math_inline` formats LaTeX instead of showing raw source.
                } else {
                    editor.update(cx, |editor, cx| {
                        editor.set_read_only(self.preview, cx);
                        editor.set_preview_links(self.preview && self.preview_links, cx);
                    });
                    return editor.clone().into_any_element();
                }
            }
        }
        if nodes.is_empty() {
            return div().into_any_element();
        }
        let mut text = String::new();
        let mut highlights = Vec::new();
        let mut links = Vec::new();
        inline(
            nodes,
            &mut text,
            &mut highlights,
            &mut links,
            HighlightStyle::default(),
            self.theme,
        );
        let highlights = super::search_highlight::apply_styles(
            &text,
            highlights,
            &self.search_query,
            self.theme.is_dark(),
        );
        let entity = cx.entity();
        let base_id = self
            .rendering_block
            .unwrap_or(0)
            .wrapping_mul(1024)
            .wrapping_add(self.leaf_cursor.get() as u64);
        if !text.contains('\n') {
            let styled = StyledText::new(text).with_highlights(highlights);
            let ranges = links.iter().map(|(range, _)| range.clone()).collect();
            return InteractiveText::new(("document-inline", base_id), styled)
                .on_click(ranges, move |index, _, cx| {
                    if let Some((_, url)) = links.get(index) {
                        entity.update(cx, |_, cx| {
                            cx.emit(DocumentEvent::LinkActivated(url.clone().into()))
                        });
                        cx.stop_propagation();
                    }
                })
                .into_any_element();
        }
        // Split soft-break lines into separate flex rows so GPUI measures wrapped
        // multi-line paragraphs accurately inside `gpui::list` without overlapping
        // subsequent blocks.
        let mut column = div().w_full().min_w_0().flex().flex_col();
        let mut offset = 0usize;
        for (line_idx, segment) in text.split('\n').enumerate() {
            let line_start = offset;
            let line_end = line_start + segment.len();
            offset = line_end + 1;
            if segment.is_empty() {
                column = column.child(div().h(px(24.)));
                continue;
            }
            let line_highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = highlights
                .iter()
                .filter_map(|(range, style)| {
                    let s = range.start.max(line_start);
                    let e = range.end.min(line_end);
                    (s < e).then_some(((s - line_start)..(e - line_start), *style))
                })
                .collect();
            let line_links: Vec<(std::ops::Range<usize>, String)> = links
                .iter()
                .filter_map(|(range, url)| {
                    let s = range.start.max(line_start);
                    let e = range.end.min(line_end);
                    (s < e).then_some(((s - line_start)..(e - line_start), url.clone()))
                })
                .collect();
            let ranges = line_links.iter().map(|(r, _)| r.clone()).collect();
            let styled = StyledText::new(segment.to_owned()).with_highlights(line_highlights);
            let entity = entity.clone();
            let line_id = base_id.wrapping_mul(64).wrapping_add(line_idx as u64);
            column = column.child(
                div().w_full().min_w_0().child(
                    InteractiveText::new(("document-inline-line", line_id), styled).on_click(
                        ranges,
                        move |index, _, cx| {
                            if let Some((_, url)) = line_links.get(index) {
                                entity.update(cx, |_, cx| {
                                    cx.emit(DocumentEvent::LinkActivated(url.clone().into()))
                                });
                                cx.stop_propagation();
                            }
                        },
                    ),
                ),
            );
        }
        column.into_any_element()
    }
    fn cached_math_block(&self, expr: &str, theme: ThemePreset) -> gpui::Div {
        let ast = {
            let mut cache = self.math_ast_cache.borrow_mut();
            if let Some(ast) = cache.get(expr) {
                ast.clone()
            } else {
                if cache.len() >= 256 {
                    cache.clear();
                }
                let parsed: Rc<[MathNode]> = parse_math(expr).into();
                cache.insert(expr.to_owned(), parsed.clone());
                parsed
            }
        };
        render_math_ast(&ast, theme)
    }
    fn next_fenced_key(&self) -> (u64, usize) {
        let ord = self.fenced_cursor.get();
        self.fenced_cursor.set(ord + 1);
        (self.rendering_block.unwrap_or(0), ord)
    }
    fn cached_extract_callout(
        &self,
        children: &[Node],
    ) -> Option<Rc<(super::CalloutHeader, Vec<Node>, Vec<(String, String)>)>> {
        if let Some(block_id) = self.rendering_block
            && self.fenced_cursor.get() == 0
        {
            let mut cache = self.callout_cache.borrow_mut();
            if let Some(entry) = cache.get(&block_id) {
                return entry.clone();
            }
            let parsed = extract_callout(children).map(Rc::new);
            cache.insert(block_id, parsed.clone());
            return parsed;
        }
        extract_callout(children).map(Rc::new)
    }
    fn render_callout_block(
        &self,
        header: super::CalloutHeader,
        raw_children: &[Node],
        body_nodes: Vec<Node>,
        evidence: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.theme;
        let t = theme.tokens();
        let (accent, _, default_border) = header.kind.colors(theme);
        let is_evidence = header.kind == super::CalloutKind::Evidence;
        let bg = if is_evidence {
            rgba((t.text << 8) | if theme.is_dark() { 0x10 } else { 0x08 })
        } else {
            rgba((accent << 8) | if theme.is_dark() { 0x1c } else { 0x10 })
        };
        let border = if is_evidence {
            rgba((default_border << 8) | 0xff)
        } else {
            rgba((accent << 8) | if theme.is_dark() { 0x38 } else { 0x33 })
        };
        let divider_border = rgba((accent << 8) | 0x26);
        let toggle_key = format!(
            "{}:{}:{}",
            self.rendering_block.unwrap_or(0),
            header.kind.default_title(),
            header.title
        );
        let is_collapsed = match header.collapsible {
            Some(default_collapsed) => self
                .collapsed_callouts
                .get(&toggle_key)
                .copied()
                .unwrap_or(default_collapsed),
            None => false,
        };
        let has_body = !body_nodes.is_empty();
        let has_evidence = !evidence.is_empty();

        let mut header_row = div()
            .id(SharedString::from(format!("callout-hdr-{toggle_key}")))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(header.kind.icon().render(15.).text_color(rgb(accent)))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(accent))
                            .child(header.title.clone()),
                    ),
            );

        if header.collapsible.is_some() {
            let key = toggle_key.clone();
            let default_collapsed = header.collapsible.unwrap_or(false);
            let chevron = if is_collapsed {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            };
            header_row = header_row
                .cursor_pointer()
                .child(chevron.render(14.).text_color(rgb(accent)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let current = this
                        .collapsed_callouts
                        .get(&key)
                        .copied()
                        .unwrap_or(default_collapsed);
                    this.collapsed_callouts.insert(key.clone(), !current);
                    cx.notify();
                }));
        }

        let mut card = div()
            .relative()
            .overflow_hidden()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2()
            .pl(px(18.))
            .pr_4()
            .py_3()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .child(
                div()
                    .absolute()
                    .top(px(8.))
                    .bottom(px(8.))
                    .left(px(6.))
                    .w(px(3.))
                    .rounded_full()
                    .bg(rgb(accent)),
            )
            .child(header_row);

        let is_editing =
            !self.preview && self.active.is_some() && self.active == self.rendering_block;
        if is_editing {
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_color(rgb(t.text))
                    .child(self.render_nodes(raw_children, cx)),
            );
        } else if !is_collapsed && has_body {
            let prev = self.render_static_rich.replace(true);
            let rendered_body = self.render_nodes(&body_nodes, cx);
            self.render_static_rich.set(prev);
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_color(rgb(t.text))
                    .child(rendered_body),
            );
        }

        if !is_editing && !is_collapsed && has_evidence {
            let mut chips = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .when(has_body, |el| {
                    el.pt_2().border_t_1().border_color(divider_border)
                });
            for (idx, (label, url)) in evidence.into_iter().enumerate() {
                let target_url: SharedString = url.into();
                chips = chips.child(
                    div()
                        .id(SharedString::from(format!("callout-ev-{toggle_key}-{idx}")))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(t.border_subtle))
                        .bg(rgb(theme.palette().surface))
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(accent)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(DocumentEvent::LinkActivated(target_url.clone()));
                        }))
                        .child(Icon::Link.render(11.).text_color(rgb(t.text_muted)))
                        .child(
                            div()
                                .max_w(px(260.))
                                .truncate()
                                .font_family(crate::code_font::family())
                                .text_size(px(11.))
                                .text_color(rgb(t.text_secondary))
                                .child(label),
                        ),
                );
            }
            card = card.child(chips);
        }

        card
    }
    fn render_nodes(&self, nodes: &[Node], cx: &mut Context<Self>) -> gpui::Div {
        self.render_nodes_in_list_item(nodes, false, cx)
    }

    fn render_nodes_in_list_item(
        &self,
        nodes: &[Node],
        ordered_item: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Debug builds have large GPUI element temporaries. Check before entering
        // the large recursive frame, even for ordinary multi-level skill lists.
        stacker::maybe_grow(512 * 1024, 2 * 1024 * 1024, || {
            self.render_nodes_inner(nodes, ordered_item, cx)
        })
    }

    #[inline(never)]
    fn render_nodes_inner(
        &self,
        nodes: &[Node],
        ordered_item: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = self.theme;
        let mut output = div().w_full().min_w_0().flex().flex_col().gap(px(10.));
        let mut index = 0;
        while let Some(node) = nodes.get(index) {
            if is_inline(node) {
                let start = index;
                while nodes.get(index).is_some_and(is_inline) {
                    index += 1;
                }
                output = output.child(div().w_full().child(self.rich(&nodes[start..index], cx)));
                continue;
            }
            index += 1;
            let element = match node {
                Node::Rule => div().h(px(1.)).my_3().bg(rgba(0x78788025)),
                Node::Element(tag, children) => match tag {
                    Tag::Heading { level, .. } => {
                        let heading_block_id = self.rendering_block;
                        let fold_info = heading_block_id.and_then(|block_id| {
                            let idx = self.index(block_id)?;
                            let child_count = self.heading_child_count(idx);
                            (child_count > 0).then_some((
                                block_id,
                                self.collapsed_headings.contains(&block_id),
                                child_count,
                            ))
                        });
                        let collapsed_state = fold_info.is_some_and(|(_, c, _)| c);
                        let (font_size, line_h): (f32, f32) = if collapsed_state {
                            match *level as u8 {
                                1 => (20., 28.),
                                2 => (16., 24.),
                                3 => (14.5, 22.),
                                _ => (14., 20.),
                            }
                        } else {
                            match *level as u8 {
                                1 => (28., 40.),
                                2 => (22., 32.),
                                3 => (18., 26.),
                                _ => (15., 24.),
                            }
                        };
                        let icon_top_offset = ((line_h - 22.) / 2.).max(0.);
                        let heading = div()
                            .when(!collapsed_state, |el| el.pt(px(8.)))
                            .line_height(px(line_h))
                            .text_size(px(font_size))
                            .font_weight(if collapsed_state {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::BOLD
                            });
                        let p = theme.palette();
                        let t = theme.tokens();
                        let is_row_hovered =
                            heading_block_id.is_some_and(|id| self.hovered == Some(id));
                        let heading_group: Option<SharedString> = heading_block_id
                            .map(|id| SharedString::from(format!("heading-row-{id}")));
                        let show_actions = !self.embedded_preview && heading_block_id.is_some();
                        let send_enabled = self.send_to_agent_enabled;
                        let action_bar = show_actions.then(|| {
                            let block_id = heading_block_id.unwrap();
                            let action_group = heading_group.clone().unwrap();
                            div()
                                .flex_shrink_0()
                                .mt(px(icon_top_offset))
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .opacity(if is_row_hovered { 1.0 } else { 0.0 })
                                .group_hover(action_group, |s| s.opacity(1.0))
                                .child(
                                    div()
                                        .id(("heading-copy-section", block_id as usize))
                                        .debug_selector(move || {
                                            format!("heading-copy-section-{block_id}")
                                        })
                                        .size(px(22.))
                                        .rounded(px(4.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(rgb(p.text_muted))
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                        })
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(idx) = this.index(block_id)
                                                && let Some((title, section)) =
                                                    this.section_markdown(idx)
                                            {
                                                cx.write_to_clipboard(
                                                    gpui::ClipboardItem::new_string(section),
                                                );
                                                cx.emit(DocumentEvent::SectionCopied(
                                                    title.into(),
                                                ));
                                            }
                                        }))
                                        .child(Icon::Copy.render(12.)),
                                )
                                .when(send_enabled, |bar| {
                                    bar.child(
                                        div()
                                            .id(("heading-send-agent", block_id as usize))
                                            .debug_selector(move || {
                                                format!("heading-send-agent-{block_id}")
                                            })
                                            .size(px(22.))
                                            .rounded(px(4.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.text_muted))
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(rgb(p.accent_tint)).text_color(rgb(p.accent))
                                            })
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                |_, _, cx| {
                                                    cx.stop_propagation();
                                                },
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(idx) = this.index(block_id)
                                                    && let Some((title, section)) =
                                                        this.section_markdown(idx)
                                                {
                                                    cx.emit(DocumentEvent::SendToAgent {
                                                        title: title.into(),
                                                        content: section.into(),
                                                    });
                                                }
                                            }))
                                            .child(Icon::Sparkles.render(12.)),
                                    )
                                })
                        });
                        if let Some((block_id, collapsed, child_count)) = fold_info {
                            let gutter_fold = !self.embedded_preview;
                            let row_group = heading_group.clone().unwrap();
                            let fold_group = row_group.clone();
                            let fold_btn = div()
                                .id(("heading-fold", block_id as usize))
                                .debug_selector(move || format!("heading-fold-{block_id}"))
                                .when(gutter_fold, |btn| {
                                    btn.absolute()
                                        .left(px(-26.))
                                        .top(px(8. + icon_top_offset))
                                })
                                .when(!gutter_fold, |btn| btn.mt(px(icon_top_offset)))
                                .size(px(22.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .opacity(if collapsed || is_row_hovered {
                                    1.0
                                } else {
                                    0.0
                                })
                                .group_hover(fold_group, |s| s.opacity(1.0))
                                .text_color(rgb(p.text_muted))
                                .cursor_pointer()
                                .hover(move |s| {
                                    s.bg(rgb(if collapsed {
                                        p.surface
                                    } else {
                                        p.surface_subtle
                                    }))
                                    .text_color(rgb(p.text))
                                })
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_heading_collapse(block_id, cx);
                                }))
                                .child(
                                    if collapsed {
                                        Icon::ChevronRight
                                    } else {
                                        Icon::ChevronDown
                                    }
                                    .render(14.),
                                );
                            div().w_full().min_w_0().child(
                                heading
                                    .id(("heading-row", block_id as usize))
                                    .group(row_group)
                                    .relative()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_start()
                                    .gap_2()
                                    .when(collapsed, |row| {
                                        row.px_3()
                                            .py_2()
                                            .rounded(px(8.))
                                        .bg(rgb(p.surface_subtle))
                                        .border_1()
                                        .border_color(rgb(t.border_subtle))
                                        .cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(rgb(p.accent_tint)).border_color(rgb(p.border))
                                        })
                                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.toggle_heading_collapse(block_id, cx);
                                        }))
                                    })
                                    .child(fold_btn)
                                    .child(div().flex_1().min_w_0().child(self.rich(children, cx)))
                                    .when(collapsed, |row| {
                                        row.child(
                                            div()
                                                .id(("heading-fold-badge", block_id as usize))
                                                .mt(px(icon_top_offset))
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded(px(999.))
                                                .bg(rgb(p.surface))
                                                .border_1()
                                                .border_color(rgb(t.border_subtle))
                                                .text_size(px(11.))
                                                .line_height(px(16.))
                                                .font_weight(FontWeight::NORMAL)
                                                .text_color(rgb(p.text_muted))
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    s.border_color(rgb(p.border))
                                                        .text_color(rgb(p.text))
                                                })
                                                .on_mouse_down(
                                                    gpui::MouseButton::Left,
                                                    |_, _, cx| {
                                                        cx.stop_propagation();
                                                    },
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_heading_collapse(block_id, cx);
                                                }))
                                                .child(format!("已折叠 {child_count} 项")),
                                        )
                                    })
                                    .children(action_bar),
                            )
                        } else if let Some(actions) = action_bar {
                            heading
                                .when_some(heading_group, |h, g| h.group(g))
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_start()
                                .gap_2()
                                .child(div().flex_1().min_w_0().child(self.rich(children, cx)))
                                .child(actions)
                        } else {
                            heading.child(self.rich(children, cx))
                        }
                    }
                    Tag::BlockQuote(_) => {
                        if let Some(callout) = self.cached_extract_callout(children) {
                            let (header, body_nodes, evidence) = callout.as_ref().clone();
                            self.render_callout_block(header, children, body_nodes, evidence, cx)
                        } else {
                            div()
                                .pl_4()
                                .py_3()
                                .pr_3()
                                .border_l_2()
                                .border_color(rgb(theme.tokens().border_strong))
                                .rounded_r(px(8.))
                                .bg(rgb(if theme.is_dark() {
                                    theme.palette().panel
                                } else {
                                    theme.palette().surface_subtle
                                }))
                                .child(self.render_nodes(children, cx))
                        }
                    }
                    Tag::List(start) => {
                        let mut list = div().flex().flex_col().gap_1();
                        for (index, item) in children.iter().enumerate() {
                            let task = item_task(item);
                            let task_index = task.is_some().then(|| {
                                let i = self.task_cursor.get();
                                self.task_cursor.set(i + 1);
                                i
                            });
                            let content = if let Node::Element(Tag::Item, children) = item {
                                if children.is_empty() {
                                    div().w_full().child(self.rich_leaf(children, true, cx))
                                } else {
                                    self.render_nodes_in_list_item(children, start.is_some(), cx)
                                }
                            } else {
                                self.render_nodes(std::slice::from_ref(item), cx)
                            };
                            let marker = match (task, task_index) {
                                (Some(done), Some(task_index)) => {
                                    self.task_control(self.rendering_block, done, task_index, cx)
                                }
                                _ => match start {
                                    Some(s) => div()
                                        .child(format!("{}.", s + index as u64))
                                        .into_any_element(),
                                    None => div()
                                        .size(px(5.))
                                        .rounded_full()
                                        .bg(rgb(theme.palette().text))
                                        .into_any_element(),
                                },
                            };
                            list = list.child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .debug_selector(|| {
                                                if start.is_some() {
                                                    "list-number-marker".into()
                                                } else {
                                                    "list-bullet-marker".into()
                                                }
                                            })
                                            .w(px(20.))
                                            .h(px(24.))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_start()
                                            .child(marker),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| {
                                                if start.is_some() {
                                                    "list-number-content".into()
                                                } else {
                                                    "list-bullet-content".into()
                                                }
                                            })
                                            .flex_1()
                                            .w(px(0.))
                                            .min_w_0()
                                            .child(content),
                                    ),
                            );
                        }
                        // Unordered continuations beneath a numbered item share
                        // its marker column; Markdown nesting remains unchanged.
                        if ordered_item && start.is_none() {
                            list.ml(px(-26.))
                        } else {
                            list
                        }
                    }
                    Tag::Paragraph
                        if children.len() == 1
                            && matches!(&children[0], Node::DisplayMath(_))
                            && (self.preview
                                || self.active.is_none()
                                || self.active != self.rendering_block) =>
                    {
                        let Node::DisplayMath(expr) = &children[0] else {
                            unreachable!()
                        };
                        self.cached_math_block(expr, theme)
                    }
                    Tag::Paragraph
                        if children
                            .iter()
                            .any(|node| matches!(node, Node::Element(Tag::Image { .. }, _))) =>
                    {
                        self.render_nodes(children, cx)
                    }
                    Tag::Paragraph
                    | Tag::Item
                    | Tag::DefinitionListTitle
                    | Tag::DefinitionListDefinition => {
                        div().w_full().min_w_0().child(self.rich(children, cx))
                    }
                    Tag::Image {
                        dest_url, title, ..
                    } => div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            img(dest_url.to_string())
                                .max_w_full()
                                .max_h(px(360.))
                                .object_fit(gpui::ObjectFit::Contain),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(theme.tokens().text_muted))
                                .child(self.highlighted_text(if title.is_empty() {
                                    plain(children)
                                } else {
                                    title.to_string()
                                })),
                        ),
                    Tag::Table(alignment) => {
                        let text_rows = children
                            .iter()
                            .filter_map(|row| match row {
                                Node::Element(Tag::TableHead | Tag::TableRow, cells) => Some(
                                    cells
                                        .iter()
                                        .map(|cell| {
                                            let nodes = if let Node::Element(
                                                Tag::TableCell,
                                                nodes,
                                            ) = cell
                                            {
                                                nodes.as_slice()
                                            } else {
                                                std::slice::from_ref(cell)
                                            };
                                            plain(nodes)
                                        })
                                        .collect::<Vec<_>>(),
                                ),
                                _ => None,
                            })
                            .collect::<Vec<_>>();
                        let layouts = table_column_layouts(&text_rows);
                        let mut table = div()
                            .w_full()
                            .min_w_0()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(theme.tokens().border_subtle))
                            .overflow_hidden();
                        for row in children {
                            if let Node::Element(row_tag, cells) = row {
                                let header = matches!(row_tag, Tag::TableHead);
                                let mut line = div().flex().bg(rgb(if header {
                                    theme.tokens().surface_hover
                                } else {
                                    theme.palette().surface
                                }));
                                for (col, cell) in cells.iter().enumerate() {
                                    let (width, flex_grow) =
                                        layouts.get(col).copied().unwrap_or((185., 1.));
                                    let mut item = div().min_w_0();
                                    item = if flex_grow > 0. {
                                        item.flex_grow(flex_grow)
                                            .flex_shrink_1()
                                            .flex_basis(gpui::relative(0.))
                                    } else {
                                        item.flex_grow_0().flex_shrink_1().flex_basis(px(width))
                                    };
                                    item = item
                                        .p_2()
                                        .border_r_1()
                                        .border_b_1()
                                        .border_color(rgb(theme.tokens().surface_muted))
                                        .text_size(px(12.));
                                    if header {
                                        item = item.font_weight(FontWeight::SEMIBOLD);
                                    }
                                    if alignment.get(col) == Some(&Alignment::Right) {
                                        item = item.text_right();
                                    }
                                    let nodes = if let Node::Element(Tag::TableCell, nodes) = cell {
                                        nodes.as_slice()
                                    } else {
                                        std::slice::from_ref(cell)
                                    };
                                    line = line.child(item.child(self.rich(nodes, cx)));
                                }
                                table = table.child(line);
                            }
                        }
                        table
                    }
                    #[cfg(feature = "mermaid")]
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| s.eq_ignore_ascii_case("mermaid")) =>
                    {
                        let source = plain(children);
                        let mut diagrams = self.embedded_mermaids.borrow_mut();
                        let diagram = diagrams
                            .entry(source.clone())
                            .or_insert_with(|| {
                                let diagram =
                                    cx.new(|_| MermaidDiagram::new(source).theme(self.theme));
                                cx.subscribe(&diagram, |_, _, event: &MermaidEvent, cx| {
                                    cx.emit(DocumentEvent::Mermaid(event.clone()));
                                })
                                .detach();
                                diagram
                            })
                            .clone();
                        diagram.update(cx, |diagram, cx| diagram.set_theme(self.theme, cx));
                        div().child(diagram)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| {
                                s.eq_ignore_ascii_case("metric")
                                    || s.eq_ignore_ascii_case("metrics")
                            }) =>
                    {
                        let source = plain(children);
                        let key = self.next_fenced_key();
                        let view = self
                            .embedded_metrics
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                let metric = cx.new(|_| MetricGrid::new(&source).theme(self.theme));
                                cx.subscribe(&metric, |this, _, event: &MetricEvent, cx| {
                                    let MetricEvent::InsertMarkdown(md) = event;
                                    this.emit_card_action(
                                        DocumentCardAction::InsertMarkdown(md.clone()),
                                        cx,
                                    );
                                })
                                .detach();
                                metric
                            })
                            .clone();
                        view.update(cx, |view, cx| {
                            view.set_source(&source, cx);
                            view.set_theme(self.theme, cx);
                        });
                        div().child(view)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| s.eq_ignore_ascii_case("timeline")) =>
                    {
                        let source = plain(children);
                        let key = self.next_fenced_key();
                        let view = self
                            .embedded_timelines
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                cx.new(|_| TimelineCard::new(&source).theme(self.theme))
                            })
                            .clone();
                        view.update(cx, |view, cx| {
                            view.set_source(&source, cx);
                            view.set_theme(self.theme, cx);
                        });
                        div().child(view)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .is_some_and(|s| {
                                s.eq_ignore_ascii_case("chart")
                                    || s.eq_ignore_ascii_case("charts")
                            }) =>
                    {
                        let source = plain(children);
                        let key = self.next_fenced_key();
                        let view = self
                            .embedded_charts
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                let chart = cx.new(|_| ChartCard::new(&source).theme(self.theme));
                                cx.subscribe(&chart, |this, _, event: &ChartEvent, cx| {
                                    let ChartEvent::InsertMarkdown(md) = event;
                                    this.emit_card_action(
                                        DocumentCardAction::InsertMarkdown(md.clone()),
                                        cx,
                                    );
                                })
                                .detach();
                                chart
                            })
                            .clone();
                        view.update(cx, |view, cx| {
                            view.set_source(&source, cx);
                            view.set_theme(self.theme, cx);
                        });
                        div().child(view)
                    }
                    Tag::CodeBlock(CodeBlockKind::Fenced(info))
                        if info
                            .split_whitespace()
                            .next()
                            .and_then(ExtraCardKind::from_language)
                            .is_some() =>
                    {
                        let lang = info.split_whitespace().next().unwrap_or_default();
                        let kind = ExtraCardKind::from_language(lang).unwrap();
                        let source = plain(children);
                        let cache_key = self.next_fenced_key();
                        let needs_replace = self
                            .embedded_extras
                            .borrow()
                            .get(&cache_key)
                            .is_some_and(|card| card.kind() != kind);
                        if needs_replace {
                            self.embedded_extras.borrow_mut().remove(&cache_key);
                        }
                        let card = self
                            .embedded_extras
                            .borrow_mut()
                            .entry(cache_key)
                            .or_insert_with(|| match kind {
                                ExtraCardKind::Tabs => {
                                    ExtraCard::Tabs(cx.new(|_| TabsCard::new(&source).theme(self.theme)))
                                }
                                ExtraCardKind::FileTree => {
                                    let tree =
                                        cx.new(|_| FileTreeCard::new(&source).theme(self.theme));
                                    cx.subscribe(&tree, |_, _, event: &FileTreeEvent, cx| {
                                        let FileTreeEvent::OpenPath(path) = event;
                                        cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                    })
                                    .detach();
                                    ExtraCard::FileTree(tree)
                                }
                                ExtraCardKind::Steps => {
                                    let steps =
                                        cx.new(|_| StepsCard::new(&source).theme(self.theme));
                                    cx.subscribe(&steps, |this, _, event: &StepsEvent, cx| {
                                        let StepsEvent::RunCommand(cmd) = event;
                                        this.emit_card_action(
                                            DocumentCardAction::RunCommand(cmd.clone()),
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Steps(steps)
                                }
                                ExtraCardKind::Kv => {
                                    ExtraCard::Kv(cx.new(|_| KvCard::new(&source).theme(self.theme)))
                                }
                                ExtraCardKind::Http => {
                                    let http = cx.new(|_| HttpCard::new(&source).theme(self.theme));
                                    cx.subscribe(&http, |this, _, event: &HttpEvent, cx| {
                                        let HttpEvent::OpenWorkbench { method, url, body } = event;
                                        this.emit_card_action(
                                            DocumentCardAction::OpenHttpRequest {
                                                method: method.clone(),
                                                url: url.clone(),
                                                body: body.clone(),
                                            },
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Http(http)
                                }
                                ExtraCardKind::Compare => {
                                    let compare =
                                        cx.new(|_| CompareCard::new(&source).theme(self.theme));
                                    cx.subscribe(&compare, |this, _, event: &CompareEvent, cx| {
                                        let CompareEvent::Adopt(name) = event;
                                        this.emit_card_action(
                                            DocumentCardAction::SubmitMessage(
                                                format!("我采纳「{name}」，请按该方案继续推进。")
                                                    .into(),
                                            ),
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Compare(compare)
                                }
                                ExtraCardKind::Review => {
                                    let review =
                                        cx.new(|_| ReviewCard::new(&source).theme(self.theme));
                                    cx.subscribe(&review, |this, _, event: &ReviewEvent, cx| {
                                        match event {
                                            ReviewEvent::OpenPath(path) => {
                                                cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                            }
                                            ReviewEvent::Submit(md) => {
                                                this.emit_card_action(
                                                    DocumentCardAction::SubmitMessage(md.clone()),
                                                    cx,
                                                );
                                            }
                                        }
                                    })
                                    .detach();
                                    ExtraCard::Review(review)
                                }
                                ExtraCardKind::Heatmap => ExtraCard::Heatmap(
                                    cx.new(|_| HeatmapCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::Funnel => ExtraCard::Funnel(
                                    cx.new(|_| FunnelCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::Log => {
                                    let log = cx.new(|_| LogCard::new(&source).theme(self.theme));
                                    cx.subscribe(&log, |_, _, event: &LogEvent, cx| {
                                        let LogEvent::OpenPath(path) = event;
                                        cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                    })
                                    .detach();
                                    ExtraCard::Log(log)
                                }
                                ExtraCardKind::Schema => ExtraCard::Schema(
                                    cx.new(|_| SchemaCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::Calc => ExtraCard::Calc(
                                    cx.new(|_| CalcCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::Form => {
                                    let form = cx.new(|_| FormCard::new(&source).theme(self.theme));
                                    cx.subscribe(&form, |this, _, event: &FormEvent, cx| {
                                        let FormEvent::Submit(md) = event;
                                        this.emit_card_action(
                                            DocumentCardAction::SubmitMessage(md.clone()),
                                            cx,
                                        );
                                    })
                                    .detach();
                                    ExtraCard::Form(form)
                                }
                                ExtraCardKind::Kanban => ExtraCard::Kanban(
                                    cx.new(|_| KanbanCard::new(&source).theme(self.theme)),
                                ),
                                ExtraCardKind::BeforeAfter => ExtraCard::BeforeAfter(
                                    cx.new(|_| BeforeAfterCard::new(&source).theme(self.theme)),
                                ),
                            })
                            .clone_handle();
                        card.set_source(&source, cx);
                        card.set_theme(self.theme, cx);
                        div().child(card.into_any_element())
                    }
                    Tag::CodeBlock(kind) => {
                        let language = match kind {
                            CodeBlockKind::Fenced(info) => info
                                .split_whitespace()
                                .next()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("text"),
                            CodeBlockKind::Indented => "text",
                        };
                        let raw = plain(children);
                        let source = raw
                            .strip_suffix("\r\n")
                            .or_else(|| raw.strip_suffix('\n'))
                            .unwrap_or(&raw)
                            .to_owned();
                        let key = self.next_fenced_key();
                        let card = self
                            .embedded_codes
                            .borrow_mut()
                            .entry(key)
                            .or_insert_with(|| {
                                cx.new(|cx| {
                                    CodeCard::new(cx, language.to_owned(), source.clone())
                                        .read_only(true)
                                        .theme(self.theme)
                                })
                            })
                            .clone();
                        card.update(cx, |card, cx| {
                            card.set_language(language.to_owned(), cx);
                            card.reload_content(source, cx);
                            card.set_theme(self.theme, cx);
                        });
                        div().child(card)
                    }
                    Tag::FootnoteDefinition(label) => div()
                        .text_size(px(12.))
                        .child(self.highlighted_text(format!("[{label}] {}", plain(children)))),
                    Tag::MetadataBlock(_) => {
                        let raw = plain(children);
                        let p = theme.palette();
                        let t = theme.tokens();
                        let mut rows: Vec<(String, String)> = Vec::new();
                        for line in raw.lines() {
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if !line.starts_with(char::is_whitespace)
                                && let Some((k, v)) = line.split_once(':')
                            {
                                let key = k.trim();
                                if !key.is_empty() {
                                    rows.push((key.to_owned(), v.trim().to_owned()));
                                    continue;
                                }
                            }
                            if let Some((_, last_val)) = rows.last_mut() {
                                if !last_val.is_empty() {
                                    last_val.push('\n');
                                }
                                last_val.push_str(trimmed);
                            } else {
                                rows.push((String::new(), trimmed.to_owned()));
                            }
                        }
                        let mut card = div()
                            .w_full()
                            .min_w_0()
                            .px_3()
                            .py_2p5()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(t.border_subtle))
                            .bg(rgb(p.surface_subtle))
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_muted))
                                    .child("文档属性"),
                            );
                        if rows.is_empty() {
                            card = card.child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .font_family(crate::code_font::family())
                                    .text_color(rgb(p.text_muted))
                                    .child(raw.trim().to_owned()),
                            );
                        } else {
                            for (key, value) in rows {
                                card = card.child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .items_start()
                                        .gap_3()
                                        .text_size(px(12.))
                                        .line_height(px(20.))
                                        .when(!key.is_empty(), |row| {
                                            row.child(
                                                div()
                                                    .w(px(136.))
                                                    .flex_shrink_0()
                                                    .font_family(crate::code_font::family())
                                                    .text_color(rgb(p.text_muted))
                                                    .child(self.highlighted_text(key)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(rgb(p.text))
                                                .child(self.highlighted_text(value)),
                                        ),
                                );
                            }
                        }
                        card
                    }
                    _ => self.render_nodes(children, cx),
                },
                Node::DisplayMath(expr)
                    if self.preview
                        || self.active.is_none()
                        || self.active != self.rendering_block =>
                {
                    self.cached_math_block(expr, theme)
                }
                _ => div().child(self.rich(std::slice::from_ref(node), cx)),
            };
            output = output.child(element);
        }
        output
    }
    fn popup(&self, id: u64, slash: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let mut popup = div()
            .id(("document-popup", id as usize))
            .debug_selector(|| "document-block-popup".into())
            .w(px(230.))
            .max_h(px(460.))
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(theme.tokens().border_subtle))
            .bg(rgb(theme.palette().surface))
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(2.))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                this.close_commands(cx);
                cx.notify();
            }));
        if slash {
            popup = popup.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(11.))
                    .text_color(rgb(theme.tokens().text_muted))
                    .child("插入块 · ↑↓ 选择 · Enter 确认"),
            );
            let commands = self.commands();
            if commands.is_empty() {
                popup = popup.child(div().p_2().child("没有匹配的块"));
            }
            for (index, command) in commands.into_iter().enumerate() {
                popup = popup.child(
                    div()
                        .id(("slash-command", index))
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .bg(if index == self.slash_index {
                            rgba(0x007aff16)
                        } else {
                            rgba(0xffffff00)
                        })
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgba(0x007aff16)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert(id, command, cx);
                        }))
                        .child(command.icon().render(14.))
                        .child(command.label()),
                );
            }
        } else {
            for (action, label, icon) in [
                ("edit", "编辑块", Icon::Pencil),
                ("source", "编辑 Markdown 源码", Icon::Code),
                ("copy", "复制块", Icon::Copy),
                ("duplicate", "创建副本", Icon::Copy),
                ("up", "上移", Icon::ArrowUp),
                ("down", "下移", Icon::ChevronDown),
                ("delete", "删除块", Icon::Trash),
            ] {
                popup = popup.child(
                    div()
                        .id(action)
                        .debug_selector(|| format!("document-block-action-{action}"))
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .text_color(rgb(if action == "delete" {
                            theme.tokens().danger_hover
                        } else {
                            theme.tokens().text
                        }))
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgba(0x78788012)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.block_action(id, action, cx);
                        }))
                        .child(icon.render(14.))
                        .child(label),
                );
            }
            if self
                .index(id)
                .is_some_and(|i| self.blocks[i].kind() == DocumentBlockKind::Table)
            {
                for (action, label) in [
                    ("row", "新增行"),
                    ("column", "新增列"),
                    ("remove-row", "删除末行"),
                    ("remove-column", "删除末列"),
                ] {
                    popup = popup.child(
                        div()
                            .id(action)
                            .px_2()
                            .py_1()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgba(0x78788012)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.table_action(id, action, cx);
                                this.menu = None;
                            }))
                            .child(label),
                    );
                }
            }
            popup = popup.child(div().h(px(1.)).my_1().bg(rgb(theme.tokens().border_subtle)));
            for &command in Command::ALL {
                popup = popup.child(
                    div()
                        .id(command.label())
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .text_size(px(12.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgba(0x78788012)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.convert(id, command, cx);
                        }))
                        .child(format!("转换为{}", command.label())),
                );
            }
        }
        popup
    }
}
/// Fragments at a visible text offset. `body` omits the suffix block marker so
/// two text blocks can join while retaining the first block's structure.
struct TextFragment {
    markdown: String,
    body: String,
    boundary: String,
    text: Option<rich_text::RichText>,
    quote_prefix: String,
}
fn text_fragment(
    block: &DocumentBlock,
    point: TextPoint,
    before: bool,
    references: &str,
) -> Option<TextFragment> {
    let fragment = match point.part {
        TextPart::Inline(index) => {
            let leaves = block_leaves(&block.markdown);
            let empty = rich_text::Leaf {
                range: 0..0,
                source: String::new(),
            };
            let leaf = leaves
                .get(index)
                .or_else(|| (index == 0 && block.markdown.is_empty()).then_some(&empty))?;
            let text = rich_text::RichText::parse(&format!("{}\n\n{references}", leaf.source));
            if !text.text.is_char_boundary(point.offset) {
                return None;
            }
            let part = text.slice_markdown(if before {
                0..point.offset
            } else {
                point.offset..text.text.len()
            });
            let line_start = block.markdown[..leaf.range.start]
                .rfind('\n')
                .map_or(0, |i| i + 1);
            let line_prefix = &block.markdown[line_start..leaf.range.start];
            let quote_prefix = line_prefix
                .chars()
                .take_while(|c| *c == '>' || c.is_whitespace())
                .collect::<String>();
            let part = if quote_prefix.contains('>') {
                part.replace('\n', &format!("\n{quote_prefix}"))
            } else {
                part
            };
            if before {
                let prefix = if point.offset == 0 {
                    if index == 0 {
                        ""
                    } else if let Some((start, _)) =
                        list_item_line(&block.markdown, leaf.range.start)
                    {
                        block.markdown[..start].trim_end_matches('\n')
                    } else {
                        &block.markdown[..leaf.range.start]
                    }
                } else {
                    &block.markdown[..leaf.range.start]
                };
                let markdown = format!("{prefix}{part}");
                TextFragment {
                    body: markdown.clone(),
                    markdown,
                    boundary: part,
                    text: Some(text),
                    quote_prefix,
                }
            } else {
                let tail = &block.markdown[leaf.range.end..];
                let body = format!("{part}{tail}");
                let markdown = if point.offset == text.text.len() {
                    tail.trim_start_matches('\n').to_owned()
                } else {
                    let line_start = block.markdown[..leaf.range.start]
                        .rfind('\n')
                        .map_or(0, |i| i + 1);
                    format!("{}{body}", &block.markdown[line_start..leaf.range.start])
                };
                TextFragment {
                    markdown,
                    body,
                    boundary: part,
                    text: Some(text),
                    quote_prefix,
                }
            }
        }
        TextPart::Source | TextPart::Code => {
            let code = point.part == TextPart::Code;
            let (language, content) = if code {
                md::code(&block.markdown)
            } else {
                (String::new(), block.markdown.clone())
            };
            if !content.is_char_boundary(point.offset) {
                return None;
            }
            let body = if before {
                &content[..point.offset]
            } else {
                &content[point.offset..]
            }
            .to_owned();
            let markdown = if code && !body.is_empty() {
                md::fence(&language, &body)
            } else {
                body.clone()
            };
            TextFragment {
                markdown,
                body,
                boundary: String::new(),
                text: None,
                quote_prefix: String::new(),
            }
        }
        TextPart::Cell(index) => {
            let mut table = md::table(&block.markdown);
            let count = table.cells.iter().map(Vec::len).sum::<usize>();
            if index >= count {
                return None;
            }
            for (current, cell) in table.cells.iter_mut().flatten().enumerate() {
                if current == index {
                    let text = rich_text::RichText::parse(&format!("{cell}\n\n{references}"));
                    if !text.text.is_char_boundary(point.offset) {
                        return None;
                    }
                    *cell = text.slice_markdown(if before {
                        0..point.offset
                    } else {
                        point.offset..text.text.len()
                    });
                } else if (before && current > index) || (!before && current < index) {
                    cell.clear();
                }
            }
            let markdown = if table.cells.iter().flatten().all(String::is_empty) {
                String::new()
            } else {
                table.markdown()
            };
            TextFragment {
                body: markdown.clone(),
                markdown,
                boundary: String::new(),
                text: None,
                quote_prefix: String::new(),
            }
        }
    };
    Some(fragment)
}
fn delete_text_selection(
    blocks: &[DocumentBlock],
    start: TextPoint,
    end: TextPoint,
) -> Option<(Vec<DocumentBlock>, Option<TextPoint>)> {
    let first = blocks.iter().position(|block| block.id == start.block)?;
    let last = blocks.iter().position(|block| block.id == end.block)?;
    if first > last {
        return None;
    }
    let references = md::references(
        &blocks
            .iter()
            .map(|b| b.markdown.as_str())
            .collect::<Vec<_>>()
            .join("\n\n"),
    );
    let prefix = text_fragment(&blocks[first], start, true, &references)?;
    let suffix = text_fragment(&blocks[last], end, false, &references)?;
    let mut replacement = Vec::new();
    let mut caret = None;
    if first == last
        && let (TextPart::Cell(a), TextPart::Cell(b)) = (start.part, end.part)
    {
        if a > b {
            return None;
        }
        let mut table = md::table(&blocks[first].markdown);
        for (index, cell) in table.cells.iter_mut().flatten().enumerate() {
            if !(a..=b).contains(&index) {
                continue;
            }
            let text = rich_text::RichText::parse(&format!("{cell}\n\n{references}"));
            *cell = if index == a {
                text.slice_markdown(0..start.offset)
            } else if index == b {
                text.slice_markdown(end.offset..text.text.len())
            } else {
                String::new()
            };
        }
        replacement.push(DocumentBlock {
            id: start.block,
            markdown: table.markdown(),
        });
        caret = Some(start);
    } else if matches!(
        (start.part, end.part),
        (TextPart::Inline(_), TextPart::Inline(_))
    ) && (first == last
        || matches!(
            (blocks[first].kind(), blocks[last].kind()),
            (
                DocumentBlockKind::Paragraph | DocumentBlockKind::Heading(_),
                DocumentBlockKind::Paragraph | DocumentBlockKind::Heading(_)
            ) | (DocumentBlockKind::List, DocumentBlockKind::List)
        ))
    {
        let (markdown, point) = if prefix.markdown.is_empty() {
            (
                suffix.markdown,
                TextPoint {
                    block: start.block,
                    part: TextPart::Inline(0),
                    offset: 0,
                },
            )
        } else {
            let mut joined = prefix.text.as_ref()?.join_markdown(
                start.offset,
                suffix.text.as_ref()?,
                end.offset,
            );
            if prefix.quote_prefix.contains('>') {
                joined = joined.replace('\n', &format!("\n{}", prefix.quote_prefix));
            }
            let before = prefix.markdown.strip_suffix(&prefix.boundary)?;
            let after = suffix.body.strip_prefix(&suffix.boundary)?;
            (format!("{before}{joined}{after}"), start)
        };
        if !markdown.is_empty() {
            replacement.push(DocumentBlock {
                id: start.block,
                markdown,
            });
            caret = Some(point);
        }
    } else {
        if !prefix.markdown.is_empty() {
            replacement.push(DocumentBlock {
                id: start.block,
                markdown: prefix.markdown,
            });
            caret = Some(start);
        }
        if !suffix.markdown.is_empty() {
            replacement.push(DocumentBlock {
                id: end.block,
                markdown: suffix.markdown,
            });
            if caret.is_none() {
                caret = Some(TextPoint {
                    offset: 0,
                    part: match end.part {
                        TextPart::Inline(_) => TextPart::Inline(0),
                        part => part,
                    },
                    ..end
                });
            }
        }
    }
    if replacement.is_empty() {
        replacement.push(DocumentBlock {
            id: start.block,
            markdown: String::new(),
        });
        caret = Some(TextPoint {
            block: start.block,
            part: TextPart::Inline(0),
            offset: 0,
        });
    }
    let mut result = blocks.to_vec();
    result.splice(first..=last, replacement);
    if let Some(point) = &mut caret
        && let TextPart::Inline(index) = point.part
        && let Some(block) = result.iter().find(|b| b.id == point.block)
    {
        let leaves = block_leaves(&block.markdown);
        if index >= leaves.len() && !leaves.is_empty() {
            point.part = TextPart::Inline(leaves.len() - 1);
            point.offset = rich_text::RichText::parse(&leaves.last()?.source)
                .text
                .len();
        }
    }
    Some((result, caret))
}
/// Whether a list item holds a task marker, and if so whether it is checked.
fn item_task(item: &Node) -> Option<bool> {
    let Node::Element(Tag::Item, children) = item else {
        return None;
    };
    for node in children {
        match node {
            Node::Task(done) => return Some(*done),
            Node::Element(Tag::Paragraph, paragraph) => {
                if let Some(Node::Task(done)) =
                    paragraph.iter().find(|n| matches!(n, Node::Task(_)))
                {
                    return Some(*done);
                }
            }
            _ => {}
        }
    }
    None
}
/// Byte offset within `line` where a list item's text starts, or None when the
/// line is not a list item.
fn item_marker_end(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    let item = rest.strip_prefix(['-', '*', '+']).and_then(|r| {
        if r.is_empty() {
            Some(r)
        } else {
            r.strip_prefix(' ')
        }
    });
    let item = match item {
        Some(item) => item,
        None => {
            let (digits, tail) = rest.split_once('.')?;
            let tail = if tail.is_empty() {
                tail
            } else {
                tail.strip_prefix(' ')?
            };
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            tail
        }
    };
    let task = item
        .strip_prefix("[ ]")
        .or_else(|| item.strip_prefix("[x]"))
        .or_else(|| item.strip_prefix("[X]"))
        .filter(|after| after.is_empty() || after.starts_with(' '));
    let text = match task {
        Some(after) => after.strip_prefix(' ').unwrap_or(after),
        None => item,
    };
    Some(line.len() - text.len())
}
/// The line of the list item whose text starts at `text_start`.
fn list_item_line(markdown: &str, text_start: usize) -> Option<(usize, usize)> {
    let line_start = markdown[..text_start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = markdown[line_start..]
        .find('\n')
        .map_or(markdown.len(), |i| line_start + i);
    let marker_end = item_marker_end(&markdown[line_start..line_end])?;
    (marker_end == text_start - line_start).then_some((line_start, line_end))
}
/// leaves() plus zero-width spans inside bare list items, so empty items stay
/// editable and keep a stable leaf index.
fn block_leaves(markdown: &str) -> Vec<rich_text::Leaf> {
    let mut leaves = rich_text::leaves(markdown);
    for (event, range) in Parser::new_ext(markdown, md::options()).into_offset_iter() {
        if !matches!(event, Event::Start(Tag::Item)) {
            continue;
        }
        let offset = range.start;
        let line = markdown[offset..].split('\n').next().unwrap_or("");
        if let Some(marker_end) = item_marker_end(line)
            && line[marker_end..].trim().is_empty()
        {
            let at = offset + marker_end;
            if !leaves
                .iter()
                .any(|l| l.range.start == at || l.range.contains(&at))
            {
                let position = leaves.iter().take_while(|l| l.range.start < at).count();
                leaves.insert(
                    position,
                    rich_text::Leaf {
                        range: at..at,
                        source: String::new(),
                    },
                );
            }
        }
    }
    leaves
}
/// Keep the surrounding list fragments and turn the empty item into its own block.
fn empty_item_paragraph(markdown: &str, leaf_index: usize) -> Option<(String, String)> {
    let leaves = block_leaves(markdown);
    let leaf = leaves.get(leaf_index)?;
    let (start, end) = list_item_line(markdown, leaf.range.start)?;
    if !leaf.source.is_empty() || !markdown[leaf.range.start..end].trim().is_empty() {
        return None;
    }
    Some((
        markdown[..start].trim_end_matches('\n').to_owned(),
        markdown[end..].trim_start_matches('\n').to_owned(),
    ))
}
/// Enter inside a list item: extend the list with a new item (unchecked for
/// tasks) that carries the text after the caret. Returns the new markdown plus
/// the new item's leaf index.
fn continue_list_item(before: &str, after: &str) -> Option<(String, usize)> {
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let line = &before[line_start..];
    let indent = &line[..line.len() - line.trim_start().len()];
    let rest = &line[line.len() - line.trim_start().len()..];
    let mut number = None;
    let item = match rest
        .strip_prefix(['-', '*', '+'])
        .and_then(|r| r.strip_prefix(' '))
    {
        Some(item) => item,
        None => {
            let (digits, tail) = rest.split_once('.')?;
            let tail = tail.strip_prefix(' ')?;
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            number = Some(digits.parse::<u64>().ok()?.checked_add(1)?);
            tail
        }
    };
    let task = item.starts_with("[ ]") || item.starts_with("[x]") || item.starts_with("[X]");
    let marker = match number {
        Some(n) => format!("{n}. "),
        None => format!("{} ", &rest[..1]),
    };
    let marker = if task {
        format!("{marker}[ ] ")
    } else {
        marker
    };
    let leaf = block_leaves(before).len();
    Some((format!("{before}\n{indent}{marker}{after}"), leaf))
}
/// Byte offset of the character inside the brackets of the Nth task marker.
fn find_task_mark(source: &str, target: usize) -> Option<usize> {
    Parser::new_ext(source, md::options())
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::TaskListMarker(_)).then_some(range.start + 1)
        })
        .nth(target)
}

fn is_inline(node: &Node) -> bool {
    match node {
        Node::Rule => false,
        Node::Element(tag, _) => matches!(
            tag,
            Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. }
        ),
        _ => true,
    }
}
#[cfg(feature = "mermaid")]
fn collect_mermaid_sources(nodes: &[Node], sources: &mut HashSet<String>) {
    collect_fenced_sources(nodes, &["mermaid"], sources);
}
fn collect_fenced_sources(nodes: &[Node], languages: &[&str], sources: &mut HashSet<String>) {
    for node in nodes {
        if let Node::Element(tag, children) = node {
            if let Tag::CodeBlock(CodeBlockKind::Fenced(info)) = tag
                && info.split_whitespace().next().is_some_and(|s| {
                    languages.iter().any(|lang| s.eq_ignore_ascii_case(lang))
                })
            {
                sources.insert(plain(children));
            } else {
                collect_fenced_sources(children, languages, sources);
            }
        }
    }
}
fn extract_callout(
    children: &[Node],
) -> Option<(super::CalloutHeader, Vec<Node>, Vec<(String, String)>)> {
    let first = children.first()?;
    let Node::Element(Tag::Paragraph, para_nodes) = first else {
        return None;
    };

    // pulldown-cmark splits punctuation like `[`, `!`, `]` into separate Text events,
    // so collect consecutive leading Text nodes up to the first newline or HardBreak.
    let mut first_line = String::new();
    let mut consumed = 0usize;
    let mut leftover_after_break: Option<String> = None;

    for (idx, node) in para_nodes.iter().enumerate() {
        match node {
            Node::Text(text) => {
                if let Some(nl) = text.find('\n') {
                    first_line.push_str(&text[..nl]);
                    consumed = idx + 1;
                    let after = &text[nl + 1..];
                    if !after.is_empty() {
                        leftover_after_break = Some(after.to_owned());
                    }
                    break;
                }
                first_line.push_str(text);
                consumed = idx + 1;
            }
            Node::Break => {
                consumed = idx + 1;
                break;
            }
            _ => break,
        }
    }

    let header = parse_callout_marker(&first_line)?;

    let mut remaining_para = Vec::new();
    if let Some(after) = leftover_after_break {
        remaining_para.push(Node::Text(after));
    }
    remaining_para.extend(para_nodes[consumed..].iter().cloned());

    let mut body = Vec::new();
    if !remaining_para.is_empty() {
        body.push(Node::Element(Tag::Paragraph, remaining_para));
    }
    body.extend(children[1..].iter().cloned());

    let mut evidence = Vec::new();
    if let Some(Node::Element(Tag::List(None), items)) = body.last()
        && !items.is_empty()
    {
        let mut extracted = Vec::new();
        let mut all_links = true;
        for item in items {
            if let Node::Element(Tag::Item, item_nodes) = item {
                let inner = if item_nodes.len() == 1
                    && let Node::Element(Tag::Paragraph, p_nodes) = &item_nodes[0]
                {
                    p_nodes.as_slice()
                } else {
                    item_nodes.as_slice()
                };
                if inner.len() == 1
                    && let Node::Element(Tag::Link { dest_url, .. }, link_children) = &inner[0]
                {
                    let label = plain(link_children);
                    extracted.push((
                        if label.is_empty() {
                            dest_url.to_string()
                        } else {
                            label
                        },
                        dest_url.to_string(),
                    ));
                    continue;
                }
            }
            all_links = false;
            break;
        }
        if all_links && !extracted.is_empty() {
            evidence = extracted;
            body.pop();
        }
    }

    Some((header, body, evidence))
}
fn nodes_contain_math(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| match node {
        Node::Math(_) => true,
        Node::Element(_, children) => nodes_contain_math(children),
        _ => false,
    })
}

fn plain(nodes: &[Node]) -> String {
    let mut text = String::new();
    inline(
        nodes,
        &mut text,
        &mut Vec::new(),
        &mut Vec::new(),
        HighlightStyle::default(),
        ThemePreset::default(),
    );
    text
}

fn is_wide_display_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x2014
            | 0x2600..=0x27BF
            | 0x3000..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x1F000..=0x1FAFF
    )
}

fn estimate_inline_text_width(text: &str, font_size: f32) -> f32 {
    text.lines()
        .map(|line| {
            line.chars()
                .take(256)
                .map(|ch| {
                    if matches!(ch, ' ' | '.' | ',' | ':' | ';' | '!' | '|' | '\'') {
                        font_size * 0.38
                    } else if is_wide_display_char(ch) {
                        font_size * 1.08
                    } else if !ch.is_ascii() {
                        font_size * 0.75
                    } else {
                        font_size * 0.62
                    }
                })
                .sum::<f32>()
        })
        .fold(0.0f32, f32::max)
}

fn cell_display_text(raw: &str) -> std::borrow::Cow<'_, str> {
    if raw.bytes().any(|b| {
        matches!(
            b,
            b'*' | b'_' | b'`' | b'[' | b']' | b'<' | b'~' | b'\\' | b'!' | b'&' | b'$' | b'^'
        )
    }) {
        std::borrow::Cow::Owned(rich_text::RichText::parse(raw).text)
    } else {
        std::borrow::Cow::Borrowed(raw)
    }
}

/// Computes `(min_width, flex_grow)` per Markdown table column so compact
/// columns (checkboxes, IDs, numbers) stay tight while prose columns share space.
fn table_column_layouts(rows: &[Vec<String>]) -> Vec<(f32, f32)> {
    const MIN_COL_WIDTH: f32 = 56.0;
    const SHORT_COL_THRESHOLD: f32 = 136.0;
    const FLEX_MIN_FLOOR: f32 = 120.0;
    const FLEX_MIN_CEIL: f32 = 220.0;
    const MAX_FLEX_WEIGHT: f32 = 480.0;
    const CELL_HORIZONTAL_PADDING: f32 = 32.0;
    const HEADER_FONT_PX: f32 = 12.5;
    const BODY_FONT_PX: f32 = 13.0;
    const MAX_SAMPLED_ROWS: usize = 200;

    let col_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    if col_count == 0 {
        return Vec::new();
    }

    let mut natural_widths = Vec::with_capacity(col_count);
    let mut layouts = Vec::with_capacity(col_count);

    for col in 0..col_count {
        let header_w = rows
            .first()
            .and_then(|row| row.get(col))
            .map_or(0.0, |cell| {
                estimate_inline_text_width(&cell_display_text(cell), HEADER_FONT_PX)
            })
            + CELL_HORIZONTAL_PADDING;
        let body_w = rows
            .iter()
            .skip(1)
            .take(MAX_SAMPLED_ROWS)
            .filter_map(|row| row.get(col))
            .map(|cell| {
                estimate_inline_text_width(&cell_display_text(cell), BODY_FONT_PX)
                    + CELL_HORIZONTAL_PADDING
            })
            .fold(0.0f32, f32::max);
        let natural_w = header_w.max(body_w).max(MIN_COL_WIDTH);
        natural_widths.push(natural_w);

        if natural_w > SHORT_COL_THRESHOLD {
            let min_width = header_w
                .clamp(FLEX_MIN_FLOOR, FLEX_MIN_CEIL)
                .min(natural_w)
                .ceil();
            layouts.push((min_width, natural_w.min(MAX_FLEX_WEIGHT)));
        } else {
            layouts.push((natural_w.ceil(), 0.0));
        }
    }

    if !layouts.iter().any(|&(_, flex)| flex > 0.0) {
        let min_w = natural_widths.iter().copied().fold(f32::INFINITY, f32::min);
        let max_w = natural_widths.iter().copied().fold(0.0f32, f32::max);
        if col_count > 1 && max_w >= min_w * 1.6 {
            for (layout, &natural_w) in layouts.iter_mut().zip(&natural_widths) {
                if natural_w >= max_w * 0.7 {
                    layout.1 = natural_w;
                }
            }
        } else {
            for (layout, &natural_w) in layouts.iter_mut().zip(&natural_widths) {
                layout.1 = natural_w;
            }
        }
    }

    layouts
}
impl Render for DocumentEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.file_preview_list.is_some() {
            return self.render_file_preview(cx);
        }
        stacker::maybe_grow(512 * 1024, 2 * 1024 * 1024, || {
            self.render_document(window, cx).into_any_element()
        })
    }
}

impl DocumentEditor {
    fn render_file_preview(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.applied_theme != self.theme {
            self.set_theme(self.theme, cx);
        }
        let list = self.file_preview_list.as_ref().unwrap().clone();
        let entity = cx.entity();
        let theme = self.theme;
        let selected_blocks = self
            .ordered_selection()
            .and_then(|(start, end)| Some((self.index(start.block)?, self.index(end.block)?)));
        let mut toc_items = Vec::new();
        let mut first_heading = None;
        for (index, block) in self.blocks.iter().enumerate() {
            if let DocumentBlockKind::Heading(level) = block.kind() {
                if first_heading.is_none() {
                    first_heading = Some(block.id);
                }
                if let Some(rendered) = self.render_blocks.get(&block.id) {
                    toc_items.push((block.id, level, index, rendered.label.clone()));
                }
            }
        }
        let hidden_flags = self.hidden_block_flags();
        let visible_indices: Rc<Vec<usize>> = Rc::new(
            (0..self.blocks.len())
                .filter(|&i| !hidden_flags[i])
                .collect(),
        );
        if list.item_count() != visible_indices.len() {
            list.reset(visible_indices.len());
            list.clone().with_uniform_item_height(px(52.));
        }
        let has_headings = !toc_items.is_empty();
        let top_slot = list.logical_scroll_top().item_ix;
        let top_index = visible_indices
            .get(top_slot)
            .copied()
            .unwrap_or(self.blocks.len());
        let scrolled_heading = toc_items
            .iter()
            .rev()
            .find(|(_, _, idx, _)| *idx <= top_index)
            .map(|(hid, _, _, _)| *hid);
        let active_heading = self
            .reveal_block
            .filter(|id| toc_items.iter().any(|(hid, _, _, _)| hid == id))
            .or(scrolled_heading)
            .or(first_heading);
        let viewport = list.clone();
        let document = entity.clone();
        let row_indices = visible_indices.clone();
        let rows = gpui::list(list, move |slot, _, cx| {
            let Some(&index) = row_indices.get(slot) else {
                return div().into_any_element();
            };
            let total_rows = row_indices.len();
            entity.update(cx, |this, cx| {
                let block = this.render_blocks[&this.blocks[index].id].clone();
                this.ensure_block_view(&block, cx);
                div()
                    .w_full()
                    .pt(px(if slot == 0 { 8. } else { 12. }))
                    .when(slot + 1 == total_rows, |row| row.pb(px(8.)))
                    .child(this.render_block(&block, index, selected_blocks, cx))
                    .into_any_element()
            })
        })
        .size_full();
        let scroll_pane = div()
            .on_children_prepainted(move |_, _, cx| {
                let width = viewport.viewport_bounds().size.width;
                document.update(cx, |this, cx| {
                    if width > px(0.) && this.layout_width != width {
                        this.layout_width = width;
                        // GPUI clears unknown row heights on width changes. Seed them
                        // after layout so wheel travel still reflects the full file.
                        viewport.clone().with_uniform_item_height(px(52.));
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("glass-document-scroll-preview")
            .debug_selector(|| "glass-document-scroll-preview".into())
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .text_size(px(14.))
            .line_height(px(24.))
            .text_color(rgb(theme.tokens().text))
            .child(rows);
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.context_menu = Some((event.position, None));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .when(
                self.toc_style == DocumentTocStyle::Classic && !self.toc_collapsed && has_headings,
                |row| row.child(self.render_classic_toc_panel(&toc_items, cx)),
            )
            .when(
                self.toc_style == DocumentTocStyle::Floating && self.toc_pinned && has_headings,
                |row| row.child(self.render_floating_toc_docked(&toc_items, active_heading, cx)),
            )
            .child(scroll_pane)
            .when(
                self.toc_style == DocumentTocStyle::Classic && self.toc_collapsed && has_headings,
                |row| row.child(self.render_classic_toc_expand_button(cx)),
            )
            .when(
                self.toc_style == DocumentTocStyle::Floating && !self.toc_pinned && has_headings,
                |row| row.child(self.render_floating_toc(&toc_items, active_heading, cx)),
            )
            .children(self.render_back_to_top(cx))
            .children(self.render_preview_context_menu(cx))
            .into_any_element()
    }

    fn render_classic_toc_panel(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        let query = self.toc_filter.read(cx).value().trim().to_lowercase();
        let classic_items: Vec<_> = toc_items
            .iter()
            .filter(|(_, _, _, label)| query.is_empty() || label.to_lowercase().contains(&query))
            .cloned()
            .collect();
        let first_match = classic_items.first().map(|(id, _, idx, _)| (*id, *idx));
        let toc = div()
            .w(px(185.))
            .flex_shrink_0()
            .overflow_hidden()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(11.))
            .text_color(rgb(theme.tokens().text_muted))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("目录"))
                    .child(
                        div()
                            .id("document-collapse-toc")
                            .debug_selector(|| "document-collapse-toc".into())
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .text_size(px(16.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgba(0x78788012)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toc_collapsed = true;
                                this.toc_anim_version = this.toc_anim_version.wrapping_add(1);
                                cx.notify();
                            }))
                            .child("«"),
                    ),
            )
            .child(self.render_toc_filter_input(first_match, cx))
            .child(
                gpui::uniform_list(
                    "document-toc-items",
                    classic_items.len(),
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        range
                            .map(|item| {
                                let (id, level, index, label) = &classic_items[item];
                                let (id, level, index) = (*id, *level, *index);
                                let collapsed = this.collapsed_headings.contains(&id);
                                div()
                                    .id(("toc", id as usize))
                                    .w_full()
                                    .h(px(24.))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .pl(px((level.saturating_sub(1) as f32) * 10.))
                                    .pr(px(4.))
                                    .overflow_hidden()
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(rgba(0x78788010)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.jump_to_toc_block(id, index, cx);
                                    }))
                                    .when(collapsed, |row| {
                                        row.child(div().text_size(px(10.)).child("▸"))
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(label.clone()),
                                    )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .min_h_0(),
            );
        if self.toc_anim_version > 0 && !cx.reduce_motion() {
            toc.with_animation(
                SharedString::from(format!("document-toc-classic:{}", self.toc_anim_version)),
                Animation::new(Duration::from_millis(200))
                    .with_easing(|delta| 1. - (1. - delta).powi(3)),
                |el, delta| {
                    el.w(px(145. + 40. * delta))
                        .ml(px(-10. * (1. - delta)))
                        .opacity(0.35 + 0.65 * delta)
                },
            )
            .into_any_element()
        } else {
            toc.into_any_element()
        }
    }

    fn render_classic_toc_expand_button(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        div()
            .id("document-expand-toc")
            .debug_selector(|| "document-expand-toc".into())
            .absolute()
            .top(px(8.))
            .left(px(8.))
            .px_2()
            .py_1()
            .rounded(px(5.))
            .bg(rgb(self.theme.palette().canvas))
            .text_size(px(11.))
            .text_color(rgb(theme.tokens().text_muted))
            .cursor_pointer()
            .hover(move |s| s.bg(rgba(0x78788012)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.toc_collapsed = false;
                this.toc_anim_version = this.toc_anim_version.wrapping_add(1);
                cx.notify();
            }))
            .child("» 目录")
    }

    fn copy_selection_or_all(&self, cx: &mut Context<Self>) {
        if let Some((start, end)) = self.ordered_selection() {
            let editors = self.text_editors();
            if let (Some(first), Some(last)) = (
                editors.iter().position(|e| e.matches(start)),
                editors.iter().position(|e| e.matches(end)),
            ) {
                let text = editors[first..=last]
                    .iter()
                    .enumerate()
                    .map(|(index, target)| {
                        let content = target.editor.read(cx).content();
                        let a = if index == 0 { start.offset } else { 0 };
                        let b = if index == last - first {
                            end.offset
                        } else {
                            content.len()
                        };
                        content.get(a..b).unwrap_or("").to_owned()
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    return;
                }
            }
        }
        let all = self.markdown();
        if !all.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(all));
        }
    }

    fn select_all_blocks(&mut self, cx: &mut Context<Self>) {
        let editors = self.text_editors();
        if let (Some(first), Some(last)) = (editors.first(), editors.last()) {
            let end_offset = last.editor.read(cx).content().len();
            self.selection = Some(DocumentSelection {
                anchor: TextPoint {
                    block: first.block,
                    part: first.part,
                    offset: 0,
                },
                head: TextPoint {
                    block: last.block,
                    part: last.part,
                    offset: end_offset,
                },
                dragging: false,
            });
            cx.notify();
        }
    }

    pub fn set_split_sync_scroll(&mut self, enabled: Option<bool>, cx: &mut Context<Self>) {
        if self.split_sync_scroll != enabled {
            self.split_sync_scroll = enabled;
            cx.notify();
        }
    }

    pub fn scroll_ratio_y(&self) -> f32 {
        if let Some(list) = &self.file_preview_list {
            let max_y = f32::from(list.max_offset_for_scrollbar().y).max(0.0);
            if max_y <= 0.5 {
                return 0.0;
            }
            return (-f32::from(list.scroll_px_offset_for_scrollbar().y) / max_y).clamp(0.0, 1.0);
        }
        let max_y = f32::from(self.scroll.max_offset().y).max(0.0);
        if max_y <= 0.5 {
            return 0.0;
        }
        (-f32::from(self.scroll.offset().y) / max_y).clamp(0.0, 1.0)
    }

    pub fn set_scroll_ratio_y(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let ratio = ratio.clamp(0.0, 1.0);
        if let Some(list) = &self.file_preview_list {
            let max_y = f32::from(list.max_offset_for_scrollbar().y).max(0.0);
            let target = -max_y * ratio;
            let current = list.scroll_px_offset_for_scrollbar();
            if (f32::from(current.y) - target).abs() > 0.5 {
                list.set_offset_from_scrollbar(gpui::point(current.x, px(target)));
                cx.notify();
            }
            return;
        }
        let max_y = f32::from(self.scroll.max_offset().y).max(0.0);
        let target = -max_y * ratio;
        let current = self.scroll.offset();
        if (f32::from(current.y) - target).abs() > 0.5 {
            self.scroll.set_offset(gpui::point(current.x, px(target)));
            cx.notify();
        }
    }

    fn heading_level_at(&self, index: usize) -> Option<u8> {
        let block = self.blocks.get(index)?;
        let kind = self
            .render_blocks
            .get(&block.id)
            .map(|b| b.kind())
            .unwrap_or_else(|| block.kind());
        match kind {
            DocumentBlockKind::Heading(level) => Some(level),
            _ => None,
        }
    }

    fn heading_child_count(&self, index: usize) -> usize {
        let Some(level) = self.heading_level_at(index) else {
            return 0;
        };
        let mut count = 0usize;
        for next in (index + 1)..self.blocks.len() {
            if let Some(next_level) = self.heading_level_at(next)
                && next_level <= level
            {
                break;
            }
            count += 1;
        }
        count
    }

    fn hidden_block_flags(&self) -> Vec<bool> {
        let mut hidden = vec![false; self.blocks.len()];
        if self.collapsed_headings.is_empty() {
            return hidden;
        }
        let mut collapsed_level: Option<u8> = None;
        for (index, block) in self.blocks.iter().enumerate() {
            if let Some(level) = self.heading_level_at(index) {
                if let Some(cl) = collapsed_level {
                    if level > cl {
                        hidden[index] = true;
                        continue;
                    }
                    collapsed_level = None;
                }
                if self.collapsed_headings.contains(&block.id) {
                    collapsed_level = Some(level);
                }
            } else if collapsed_level.is_some() {
                hidden[index] = true;
            }
        }
        hidden
    }

    fn has_foldable_headings(&self) -> bool {
        (0..self.blocks.len()).any(|i| self.heading_child_count(i) > 0)
    }

    fn expand_ancestors_of(&mut self, target_index: usize) {
        if self.collapsed_headings.is_empty() || target_index >= self.blocks.len() {
            return;
        }
        let mut current_level = self.heading_level_at(target_index).unwrap_or(u8::MAX);
        for i in (0..target_index).rev() {
            if let Some(level) = self.heading_level_at(i)
                && level < current_level
            {
                self.collapsed_headings.remove(&self.blocks[i].id);
                current_level = level;
                if level == 1 {
                    break;
                }
            }
        }
    }

    fn visible_slot_for_block(&self, target_index: usize) -> usize {
        let hidden = self.hidden_block_flags();
        hidden
            .iter()
            .take(target_index.min(hidden.len()))
            .filter(|&&is_hidden| !is_hidden)
            .count()
    }

    fn sync_file_preview_list_for_fold(&mut self) {
        if let Some(list) = self.file_preview_list.clone() {
            let visible = self
                .hidden_block_flags()
                .into_iter()
                .filter(|&is_hidden| !is_hidden)
                .count();
            list.reset(visible);
            list.with_uniform_item_height(px(52.));
        }
    }

    pub fn toggle_heading_collapse(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.collapsed_headings.remove(&id) {
            self.collapsed_headings.insert(id);
        }
        if let Some(active) = self.active
            && let Some(idx) = self.index(active)
            && self.hidden_block_flags().get(idx).copied().unwrap_or(false)
        {
            self.active = None;
        }
        self.sync_file_preview_list_for_fold();
        cx.notify();
    }

    pub fn collapse_all_headings(&mut self, cx: &mut Context<Self>) {
        self.collapsed_headings.clear();
        for index in 0..self.blocks.len() {
            if self.heading_child_count(index) > 0 {
                self.collapsed_headings.insert(self.blocks[index].id);
            }
        }
        if let Some(active) = self.active
            && let Some(idx) = self.index(active)
            && self.hidden_block_flags().get(idx).copied().unwrap_or(false)
        {
            self.active = None;
        }
        self.sync_file_preview_list_for_fold();
        cx.notify();
    }

    pub fn expand_all_headings(&mut self, cx: &mut Context<Self>) {
        if self.collapsed_headings.is_empty() {
            return;
        }
        self.collapsed_headings.clear();
        self.sync_file_preview_list_for_fold();
        cx.notify();
    }

    pub fn set_send_to_agent_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.send_to_agent_enabled != enabled {
            self.send_to_agent_enabled = enabled;
            cx.notify();
        }
    }

    pub fn scroll_to_top(&mut self, cx: &mut Context<Self>) {
        self.set_scroll_ratio_y(0.0, cx);
    }

    /// Render Markdown to a self-contained HTML document with responsive typography,
    /// styled tables/code blocks, and Mermaid diagram support.
    pub fn export_standalone_html(title: &str, markdown: &str) -> String {
        use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd, html};
        let mut options = Options::empty();
        options.insert(Options::ENABLE_TABLES);
        options.insert(Options::ENABLE_STRIKETHROUGH);
        options.insert(Options::ENABLE_TASKLISTS);
        options.insert(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);

        let mut events = Vec::new();
        let mut in_mermaid = false;
        let mut mermaid_buf = String::new();
        let mut has_mermaid = false;
        for event in Parser::new_ext(markdown, options) {
            match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(ref lang)))
                    if lang.trim().eq_ignore_ascii_case("mermaid") =>
                {
                    in_mermaid = true;
                    mermaid_buf.clear();
                    has_mermaid = true;
                }
                Event::End(TagEnd::CodeBlock) if in_mermaid => {
                    in_mermaid = false;
                    let escaped = mermaid_buf
                        .replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;");
                    events.push(Event::Html(
                        format!("<div class=\"mermaid\">\n{escaped}\n</div>\n").into(),
                    ));
                }
                Event::Text(text) if in_mermaid => {
                    mermaid_buf.push_str(&text);
                }
                other => events.push(other),
            }
        }
        let mut body = String::new();
        html::push_html(&mut body, events.into_iter());
        let escaped_title = title
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let mermaid_script = if has_mermaid {
            "<script type=\"module\">import mermaid from 'https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs';mermaid.initialize({startOnLoad:true,theme:'default'});</script>"
        } else {
            ""
        };
        format!(
            r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>{escaped_title}</title>
<style>
  :root {{ color-scheme: light dark; }}
  body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif; line-height: 1.7; max-width: 880px; margin: 0 auto; padding: 36px 24px 64px; color: #1f2328; background: #ffffff; }}
  @media (prefers-color-scheme: dark) {{ body {{ color: #e6edf3; background: #0d1117; }} pre, code {{ background: #161b22; }} table th {{ background: #161b22; }} table td, table th {{ border-color: #30363d; }} blockquote {{ border-color: #30363d; color: #8b949e; }} }}
  h1, h2, h3, h4 {{ margin-top: 1.5em; margin-bottom: 0.6em; font-weight: 600; line-height: 1.3; }}
  h1 {{ font-size: 1.9em; border-bottom: 1px solid #d0d7de; padding-bottom: 0.3em; }}
  h2 {{ font-size: 1.45em; border-bottom: 1px solid #eaeef2; padding-bottom: 0.25em; }}
  pre {{ padding: 14px 16px; border-radius: 8px; overflow-x: auto; background: #f6f8fa; font-size: 0.9em; }}
  code {{ font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; padding: 0.15em 0.35em; border-radius: 4px; background: #f6f8fa; font-size: 0.9em; }}
  pre code {{ padding: 0; background: transparent; }}
  table {{ border-collapse: collapse; width: 100%; margin: 16px 0; }}
  table th, table td {{ border: 1px solid #d0d7de; padding: 8px 12px; text-align: left; }}
  table th {{ background: #f6f8fa; font-weight: 600; }}
  blockquote {{ margin: 12px 0; padding: 4px 16px; border-left: 4px solid #d0d7de; color: #57606a; }}
  img {{ max-width: 100%; height: auto; border-radius: 6px; }}
  .mermaid {{ margin: 20px 0; text-align: center; }}
</style>
</head>
<body>
{body}
{mermaid_script}
</body>
</html>
"#
        )
    }

    pub fn open_toc_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.toc_style {
            DocumentTocStyle::Classic => {
                if self.toc_collapsed {
                    self.toc_collapsed = false;
                    self.toc_anim_version = self.toc_anim_version.wrapping_add(1);
                }
            }
            DocumentTocStyle::Floating => {
                if !self.toc_pinned {
                    self.toc_pinned = true;
                    self.toc_hovered = false;
                    self.toc_anim_version = self.toc_anim_version.wrapping_add(1);
                }
            }
        }
        let focus = self.toc_filter.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Return normalized vertical scroll ratios (0.0..=1.0) for each visible heading
    /// so split-view sync scroll can interpolate smoothly between heading anchors.
    pub fn heading_anchor_ratios(&self) -> Vec<(String, f32)> {
        let hidden = self.hidden_block_flags();
        let total_visible = hidden.iter().filter(|&&h| !h).count();
        if total_visible <= 1 {
            return Vec::new();
        }
        let denom = (total_visible - 1) as f32;
        let mut anchors = Vec::new();
        let mut visible_slot = 0usize;
        for (idx, block) in self.blocks.iter().enumerate() {
            if hidden.get(idx).copied().unwrap_or(false) {
                continue;
            }
            if matches!(block.kind(), DocumentBlockKind::Heading(_)) {
                let label = self
                    .render_blocks
                    .get(&block.id)
                    .map(|rb| rb.label.to_string())
                    .unwrap_or_default();
                anchors.push((label, (visible_slot as f32 / denom).clamp(0.0, 1.0)));
            }
            visible_slot += 1;
        }
        anchors
    }

    fn section_markdown(&self, heading_index: usize) -> Option<(String, String)> {
        let level = self.heading_level_at(heading_index)?;
        let mut end = self.blocks.len();
        for idx in (heading_index + 1)..self.blocks.len() {
            if let Some(next_level) = self.heading_level_at(idx)
                && next_level <= level
            {
                end = idx;
                break;
            }
        }
        let title = self
            .render_blocks
            .get(&self.blocks[heading_index].id)
            .map(|rb| rb.label.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "本节".to_owned());
        let markdown = self.blocks[heading_index..end]
            .iter()
            .map(|b| b.markdown.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        Some((title, markdown))
    }

    fn render_back_to_top(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.embedded_preview || self.scroll_ratio_y() <= 0.08 {
            return None;
        }
        let p = self.theme.palette();
        let t = self.theme.tokens();
        Some(
            div()
                .id("document-back-to-top")
                .debug_selector(|| "document-back-to-top".into())
                .absolute()
                .right(px(20.))
                .bottom(px(20.))
                .h(px(30.))
                .px_2p5()
                .rounded(px(999.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(t.border_subtle))
                .shadow_md()
                .flex()
                .items_center()
                .gap(px(4.))
                .text_size(px(12.))
                .text_color(rgb(p.text_muted))
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.scroll_to_top(cx);
                }))
                .child(Icon::ChevronUp.render(13.))
                .child("顶部")
                .into_any_element(),
        )
    }

    fn render_toc_filter_input(
        &self,
        first_match: Option<(u64, usize)>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let p = self.theme.palette();
        let t = self.theme.tokens();
        div()
            .h(px(26.))
            .w_full()
            .flex_shrink_0()
            .px_2()
            .mb_1()
            .rounded(px(6.))
            .bg(rgb(p.surface_subtle))
            .border_1()
            .border_color(rgb(t.border_subtle))
            .flex()
            .items_center()
            .gap(px(4.))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter"
                    && let Some((id, idx)) = first_match
                {
                    cx.stop_propagation();
                    this.jump_to_toc_block(id, idx, cx);
                }
            }))
            .child(Icon::Search.render(12.).text_color(rgb(p.text_muted)))
            .child(
                div()
                    .flex_1()
                    .w(px(0.))
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.toc_filter.clone()),
            )
    }

    fn jump_to_toc_block(&mut self, id: u64, index: usize, cx: &mut Context<Self>) {
        self.expand_ancestors_of(index);
        self.collapsed_headings.remove(&id);
        self.sync_file_preview_list_for_fold();
        let slot = self.visible_slot_for_block(index);
        self.reveal_block = Some(id);
        if let Some(list) = &self.file_preview_list {
            list.scroll_to_reveal_item(slot);
        } else {
            self.scroll
                .scroll_to_top_of_item(slot + usize::from(self.title.is_some()));
        }
        cx.notify();
    }

    fn render_preview_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (position, active_submenu) = self.context_menu?;
        let p = self.theme.palette();
        let current_width = self.content_width;
        let current_toc_style = self.toc_style;
        let width_open = active_submenu == Some(PreviewSubmenu::ContentWidth);
        let toc_open = active_submenu == Some(PreviewSubmenu::TocStyle);

        let width_row = div()
            .id("document-context-width-trigger")
            .debug_selector(|| "document-context-width-trigger".into())
            .h(px(30.))
            .px(px(10.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .text_size(px(12.))
            .cursor_pointer()
            .when(width_open, |el| {
                el.bg(rgb(p.accent)).text_color(rgb(0xffffff))
            })
            .when(!width_open, |el| {
                el.text_color(rgb(p.text))
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
            })
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered
                    && let Some((pos, open)) = this.context_menu
                    && open != Some(PreviewSubmenu::ContentWidth)
                {
                    this.context_menu = Some((pos, Some(PreviewSubmenu::ContentWidth)));
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if let Some((pos, open)) = this.context_menu {
                    let next = if open == Some(PreviewSubmenu::ContentWidth) {
                        None
                    } else {
                        Some(PreviewSubmenu::ContentWidth)
                    };
                    this.context_menu = Some((pos, next));
                    cx.notify();
                }
            }))
            .child("正文宽度")
            .child(Icon::ChevronRight.render(12.));

        let toc_row = div()
            .id("document-context-toc-trigger")
            .debug_selector(|| "document-context-toc-trigger".into())
            .h(px(30.))
            .px(px(10.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .text_size(px(12.))
            .cursor_pointer()
            .when(toc_open, |el| {
                el.bg(rgb(p.accent)).text_color(rgb(0xffffff))
            })
            .when(!toc_open, |el| {
                el.text_color(rgb(p.text))
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
            })
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered
                    && let Some((pos, open)) = this.context_menu
                    && open != Some(PreviewSubmenu::TocStyle)
                {
                    this.context_menu = Some((pos, Some(PreviewSubmenu::TocStyle)));
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if let Some((pos, open)) = this.context_menu {
                    let next = if open == Some(PreviewSubmenu::TocStyle) {
                        None
                    } else {
                        Some(PreviewSubmenu::TocStyle)
                    };
                    this.context_menu = Some((pos, next));
                    cx.notify();
                }
            }))
            .child("目录形态")
            .child(Icon::ChevronRight.render(12.));

        let submenu = match active_submenu {
            Some(PreviewSubmenu::ContentWidth) => {
                let mut panel = super::context_menu_surface_with_preferences(
                    "document-context-width-submenu",
                    self.theme,
                    132.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
                for preset in DocumentContentWidth::ALL.iter().copied() {
                    let checked = current_width == preset;
                    let id_str = format!("document-width-{preset:?}").to_lowercase();
                    let debug_id = id_str.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(id_str))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(8.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .child(div().w(px(14.)).flex().items_center().justify_center().when(
                                checked,
                                |slot| {
                                    slot.child(Icon::Check.render(12.).text_color(rgb(p.accent)))
                                },
                            ))
                            .child(preset.label())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.context_menu = None;
                                this.set_content_width(preset, cx);
                                cx.emit(DocumentEvent::ContentWidthChanged(preset));
                            })),
                    );
                }
                Some(div().mt(px(72.)).child(panel))
            }
            Some(PreviewSubmenu::TocStyle) => {
                let mut panel = super::context_menu_surface_with_preferences(
                    "document-context-toc-submenu",
                    self.theme,
                    132.,
                    cx,
                )
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
                for style in DocumentTocStyle::ALL.iter().copied() {
                    let checked = current_toc_style == style;
                    let id_str = format!("document-toc-style-{style:?}").to_lowercase();
                    let debug_id = id_str.clone();
                    panel = panel.child(
                        div()
                            .id(SharedString::from(id_str))
                            .debug_selector(move || debug_id.clone())
                            .h(px(28.))
                            .px(px(8.))
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .child(div().w(px(14.)).flex().items_center().justify_center().when(
                                checked,
                                |slot| {
                                    slot.child(Icon::Check.render(12.).text_color(rgb(p.accent)))
                                },
                            ))
                            .child(style.label())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.context_menu = None;
                                this.set_toc_style(style, cx);
                                cx.emit(DocumentEvent::TocStyleChanged(style));
                            })),
                    );
                }
                Some(div().mt(px(104.)).child(panel))
            }
            None => None,
        };

        let copy_shortcut = if cfg!(target_os = "macos") {
            "⌘C"
        } else {
            "Ctrl+C"
        };
        let select_all_shortcut = if cfg!(target_os = "macos") {
            "⌘A"
        } else {
            "Ctrl+A"
        };

        let has_foldable = self.has_foldable_headings();
        let any_collapsed = !self.collapsed_headings.is_empty();
        let split_sync = self.split_sync_scroll;
        let menu = super::context_menu_surface_with_preferences(
            "document-preview-context-menu",
            self.theme,
            168.,
            cx,
        )
        .flex()
        .flex_col()
        .gap(px(2.))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .id("document-context-copy")
                .h(px(30.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(12.))
                .text_color(rgb(p.text))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered
                        && let Some((pos, Some(_))) = this.context_menu
                    {
                        this.context_menu = Some((pos, None));
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.context_menu = None;
                    this.copy_selection_or_all(cx);
                    cx.notify();
                }))
                .child("复制")
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(copy_shortcut),
                ),
        )
        .child(
            div()
                .id("document-context-select-all")
                .h(px(30.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(12.))
                .text_color(rgb(p.text))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if *hovered
                        && let Some((pos, Some(_))) = this.context_menu
                    {
                        this.context_menu = Some((pos, None));
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.context_menu = None;
                    this.select_all_blocks(cx);
                }))
                .child("全选")
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(select_all_shortcut),
                ),
        )
        .when(has_foldable, |menu| {
            menu.child(super::menu_separator(self.theme))
                .child(
                    div()
                        .id("document-context-collapse-all")
                        .debug_selector(|| "document-context-collapse-all".into())
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.))
                        .text_color(rgb(p.text))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgb(p.surface_subtle)))
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if *hovered
                                && let Some((pos, Some(_))) = this.context_menu
                            {
                                this.context_menu = Some((pos, None));
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            this.collapse_all_headings(cx);
                        }))
                        .child("折叠全部"),
                )
                .child(
                    div()
                        .id("document-context-expand-all")
                        .debug_selector(|| "document-context-expand-all".into())
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.))
                        .text_color(rgb(if any_collapsed { p.text } else { p.text_muted }))
                        .when(any_collapsed, |row| {
                            row.cursor_pointer().hover(move |s| s.bg(rgb(p.surface_subtle)))
                        })
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if *hovered
                                && let Some((pos, Some(_))) = this.context_menu
                            {
                                this.context_menu = Some((pos, None));
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            if any_collapsed {
                                this.expand_all_headings(cx);
                            } else {
                                cx.notify();
                            }
                        }))
                        .child("展开全部"),
                )
        })
        .when_some(split_sync, |menu, enabled| {
            menu.child(super::menu_separator(self.theme)).child(
                div()
                    .id("document-context-sync-scroll")
                    .debug_selector(|| "document-context-sync-scroll".into())
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.surface_subtle)))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if *hovered
                            && let Some((pos, Some(_))) = this.context_menu
                        {
                            this.context_menu = Some((pos, None));
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let next = !enabled;
                        this.split_sync_scroll = Some(next);
                        this.context_menu = None;
                        cx.emit(DocumentEvent::SyncScrollToggled(next));
                        cx.notify();
                    }))
                    .child("同步滚动")
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(if enabled { p.accent } else { p.text_muted }))
                            .child(if enabled { "✓" } else { "" }),
                    ),
            )
        })
        .child(super::menu_separator(self.theme))
        .child(width_row)
        .child(toc_row);

        let container = div()
            .flex()
            .items_start()
            .gap(px(4.))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if this.context_menu.take().is_some() {
                    cx.notify();
                }
            }))
            .child(menu)
            .children(submenu);

        Some(
            gpui::deferred(
                gpui::anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(container),
            )
            .with_priority(60)
            .into_any_element(),
        )
    }

    fn render_block(
        &mut self,
        block: &RenderBlock,
        index: usize,
        selected_blocks: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let id = block.id;
        let kind = block.kind();
        let active = self.active == Some(id) && !self.preview;
        let theme = self.theme;
        if self.block_needs_view(block) {
            self.ensure_block_view(block, cx);
        }
        if self.file_preview_list.is_none() {
            self.rendered_blocks.insert(id);
        }
        let mut content = div()
            .flex_1()
            .min_w_0()
            .max_w_full()
            .w(px(0.))
            .flex()
            .flex_col();
        if kind == DocumentBlockKind::Code && self.source_mode != Some(id) {
            self.views[&id]
                .source
                .update(cx, |editor, cx| editor.set_read_only(self.preview, cx));
            let (language, source) = block.code.as_ref().expect("cached code block").clone();
            let is_metric = language.eq_ignore_ascii_case("metric")
                || language.eq_ignore_ascii_case("metrics");
            let is_timeline = language.eq_ignore_ascii_case("timeline");
            let is_chart = language.eq_ignore_ascii_case("chart")
                || language.eq_ignore_ascii_case("charts");
            let extra_kind = ExtraCardKind::from_language(&language);
            #[cfg(feature = "mermaid")]
            let is_mermaid = language.eq_ignore_ascii_case("mermaid");
            #[cfg(not(feature = "mermaid"))]
            let is_mermaid = false;

            if let Some(ekind) = extra_kind {
                let source_editor = self.views[&id].source.clone();
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.metric = None;
                view.timeline = None;
                view.chart = None;
                if view.extra.as_ref().is_some_and(|e| e.kind() != ekind) {
                    view.extra = None;
                }
                let card = view
                    .extra
                    .get_or_insert_with(|| match ekind {
                        ExtraCardKind::Tabs => ExtraCard::Tabs(cx.new(|_| {
                            TabsCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::FileTree => {
                            let tree = cx.new(|_| {
                                FileTreeCard::new(source.clone())
                                    .theme(self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&tree, |_, _, event: &FileTreeEvent, cx| {
                                let FileTreeEvent::OpenPath(path) = event;
                                cx.emit(DocumentEvent::LinkActivated(path.clone()));
                            })
                            .detach();
                            ExtraCard::FileTree(tree)
                        }
                        ExtraCardKind::Steps => {
                            let steps = cx.new(|_| {
                                StepsCard::new(source.clone())
                                    .theme(self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&steps, |this, _, event: &StepsEvent, cx| {
                                let StepsEvent::RunCommand(cmd) = event;
                                this.emit_card_action(
                                    DocumentCardAction::RunCommand(cmd.clone()),
                                    cx,
                                );
                            })
                            .detach();
                            ExtraCard::Steps(steps)
                        }
                        ExtraCardKind::Kv => ExtraCard::Kv(cx.new(|_| {
                            KvCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Http => {
                            let http = cx.new(|_| {
                                HttpCard::new(source.clone())
                                    .theme(self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&http, |this, _, event: &HttpEvent, cx| {
                                let HttpEvent::OpenWorkbench { method, url, body } = event;
                                this.emit_card_action(
                                    DocumentCardAction::OpenHttpRequest {
                                        method: method.clone(),
                                        url: url.clone(),
                                        body: body.clone(),
                                    },
                                    cx,
                                );
                            })
                            .detach();
                            ExtraCard::Http(http)
                        }
                        ExtraCardKind::Compare => {
                            let compare = cx.new(|_| {
                                CompareCard::new(source.clone())
                                    .theme(self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&compare, |this, _, event: &CompareEvent, cx| {
                                let CompareEvent::Adopt(name) = event;
                                this.emit_card_action(
                                    DocumentCardAction::SubmitMessage(
                                        format!("我采纳「{name}」，请按该方案继续推进。").into(),
                                    ),
                                    cx,
                                );
                            })
                            .detach();
                            ExtraCard::Compare(compare)
                        }
                        ExtraCardKind::Review => {
                            let review = cx.new(|_| {
                                ReviewCard::new(source.clone())
                                    .theme(self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&review, |this, _, event: &ReviewEvent, cx| match event {
                                ReviewEvent::OpenPath(path) => {
                                    cx.emit(DocumentEvent::LinkActivated(path.clone()));
                                }
                                ReviewEvent::Submit(md) => {
                                    this.emit_card_action(
                                        DocumentCardAction::SubmitMessage(md.clone()),
                                        cx,
                                    );
                                }
                            })
                            .detach();
                            ExtraCard::Review(review)
                        }
                        ExtraCardKind::Heatmap => ExtraCard::Heatmap(cx.new(|_| {
                            HeatmapCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Funnel => ExtraCard::Funnel(cx.new(|_| {
                            FunnelCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Log => {
                            let log = cx.new(|_| {
                                LogCard::new(source.clone())
                                    .theme(self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&log, |_, _, event: &LogEvent, cx| {
                                let LogEvent::OpenPath(path) = event;
                                cx.emit(DocumentEvent::LinkActivated(path.clone()));
                            })
                            .detach();
                            ExtraCard::Log(log)
                        }
                        ExtraCardKind::Schema => ExtraCard::Schema(cx.new(|_| {
                            SchemaCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Calc => ExtraCard::Calc(cx.new(|_| {
                            CalcCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::Form => {
                            let form = cx.new(|_| {
                                FormCard::new(source.clone())
                                    .theme(self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&form, |this, _, event: &FormEvent, cx| {
                                let FormEvent::Submit(md) = event;
                                this.emit_card_action(
                                    DocumentCardAction::SubmitMessage(md.clone()),
                                    cx,
                                );
                            })
                            .detach();
                            ExtraCard::Form(form)
                        }
                        ExtraCardKind::Kanban => ExtraCard::Kanban(cx.new(|_| {
                            KanbanCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                        ExtraCardKind::BeforeAfter => ExtraCard::BeforeAfter(cx.new(|_| {
                            BeforeAfterCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })),
                    })
                    .clone_handle();
                card.set_source(&source, cx);
                card.set_theme(self.theme, cx);
                content = content.child(card.into_any_element());
            } else if is_metric {
                let source_editor = self.views[&id].source.clone();
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.timeline = None;
                view.chart = None;
                view.extra = None;
                let metric = view
                    .metric
                    .get_or_insert_with(|| {
                        let metric = cx.new(|_| {
                            MetricGrid::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        });
                        cx.subscribe(&metric, |this, _, event: &MetricEvent, cx| {
                            let MetricEvent::InsertMarkdown(md) = event;
                            this.emit_card_action(
                                DocumentCardAction::InsertMarkdown(md.clone()),
                                cx,
                            );
                        })
                        .detach();
                        metric
                    })
                    .clone();
                metric.update(cx, |metric, cx| {
                    metric.set_source(&source, cx);
                    metric.set_theme(self.theme, cx);
                });
                content = content.child(metric);
            } else if is_timeline {
                let source_editor = self.views[&id].source.clone();
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.metric = None;
                view.chart = None;
                view.extra = None;
                let timeline = view
                    .timeline
                    .get_or_insert_with(|| {
                        cx.new(|_| {
                            TimelineCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        })
                    })
                    .clone();
                timeline.update(cx, |timeline, cx| {
                    timeline.set_source(&source, cx);
                    timeline.set_theme(self.theme, cx);
                });
                content = content.child(timeline);
            } else if is_chart {
                let source_editor = self.views[&id].source.clone();
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.metric = None;
                view.timeline = None;
                view.extra = None;
                let chart = view
                    .chart
                    .get_or_insert_with(|| {
                        let chart = cx.new(|_| {
                            ChartCard::new(source.clone())
                                .theme(self.theme)
                                .source_editor(source_editor)
                        });
                        cx.subscribe(&chart, |this, _, event: &ChartEvent, cx| {
                            let ChartEvent::InsertMarkdown(md) = event;
                            this.emit_card_action(
                                DocumentCardAction::InsertMarkdown(md.clone()),
                                cx,
                            );
                        })
                        .detach();
                        chart
                    })
                    .clone();
                chart.update(cx, |chart, cx| {
                    chart.set_source(&source, cx);
                    chart.set_theme(self.theme, cx);
                });
                content = content.child(chart);
            } else if is_mermaid {
                #[cfg(feature = "mermaid")]
                {
                    let source_editor = self.views[&id].source.clone();
                    let view = self.views.get_mut(&id).unwrap();
                    view.metric = None;
                    view.timeline = None;
                    view.chart = None;
                    view.extra = None;
                    let diagram = view
                        .mermaid
                        .get_or_insert_with(|| {
                            let diagram = cx.new(|_| {
                                MermaidDiagram::new(source.clone())
                                    .theme(self.theme)
                                    .source_editor(source_editor)
                            });
                            cx.subscribe(&diagram, |_, _, event: &MermaidEvent, cx| {
                                cx.emit(DocumentEvent::Mermaid(event.clone()));
                            })
                            .detach();
                            diagram
                        })
                        .clone();
                    diagram.update(cx, |diagram, cx| {
                        diagram.set_source(source, cx);
                        diagram.set_theme(self.theme, cx);
                    });
                    content = content.child(diagram);
                }
            } else {
                let view = self.views.get_mut(&id).unwrap();
                #[cfg(feature = "mermaid")]
                {
                    view.mermaid = None;
                }
                view.metric = None;
                view.timeline = None;
                view.chart = None;
                view.extra = None;
                content = content.child(self.views[&id].source.clone());
            }
        } else if kind == DocumentBlockKind::Table && self.source_mode != Some(id) {
            if let Some(table) = &self.views[&id].table {
                content = content.child(table.clone());
            }
            for editor in &self.views[&id].cell_editors {
                editor.update(cx, |editor, cx| {
                    editor.set_read_only(self.preview, cx);
                    editor.set_preview_links(self.preview && self.preview_links, cx);
                });
            }
        } else if self.source_mode == Some(id) && active {
            content = content.child(self.views[&id].source.clone());
        } else {
            self.rendering_block = Some(id);
            self.leaf_cursor.set(0);
            self.fenced_cursor.set(0);
            self.task_cursor.set(0);
            if block.markdown.is_empty() {
                content = content.child(self.views[&id].inline[0].clone());
            } else {
                content = content.child(self.render_nodes(&block.nodes, cx));
            }
            self.rendering_block = None;
        }
        let heading_level = match kind {
            DocumentBlockKind::Heading(level) => Some(level),
            _ => None,
        };
        let handle_label: SharedString = heading_level
            .map(|level| format!("H{level}").into())
            .unwrap_or_else(|| "⠿".into());
        let mut handle = div()
            .id(("block-handle", id as usize))
            .w(px(26.))
            .h(px(26.))
            .flex_shrink_0()
            .rounded(px(5.))
            .text_color(rgb(theme.tokens().text_muted))
            .text_center()
            .opacity(
                if !self.preview
                    && (self.hovered == Some(id)
                        || (heading_level.is_none() && (active || self.menu == Some(id))))
                {
                    1.
                } else {
                    0.
                },
            )
            .cursor_move()
            .hover(move |s| s.bg(rgba(0x78788018)))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if this.preview {
                    return;
                }
                this.menu = if this.menu == Some(id) {
                    None
                } else {
                    Some(id)
                };
                this.slash = None;
                cx.notify();
            }))
            .child(handle_label);
        if heading_level.is_some() {
            let has_fold = self.heading_child_count(index) > 0 && !self.embedded_preview;
            handle = handle
                .mt(px(8.))
                .when(has_fold, |h| h.relative().left(px(-20.)))
                .flex()
                .items_center()
                .justify_center()
                .font_family(crate::code_font::family())
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme.palette().text_muted));
        }
        if !self.preview {
            handle = handle.on_drag(
                BlockDrag {
                    theme: self.theme,
                    owner: cx.entity_id(),
                    id,
                    label: block.label.chars().take(35).collect::<String>().into(),
                },
                |drag, _, _, cx| cx.new(|_| drag.clone()),
            );
        }
        let fully_selected =
            selected_blocks.is_some_and(|(first, last)| first < index && index < last);
        let mut row = div()
            .id(("document-block", id as usize))
            .relative()
            .bg(if fully_selected {
                rgba(0x007aff18)
            } else {
                rgba(0xffffff00)
            })
            .w_full()
            .when_some(self.content_width.max_width(), |row, w| row.max_w(px(w)))
            .flex_shrink_0()
            .mx_auto()
            .when(!self.embedded_preview, |row| row.px_5())
            .flex()
            .items_start()
            .gap(px(8.))
            .border_t_2()
            .border_color(rgba(0xffffff00))
            .drag_over::<BlockDrag>(move |style, _, _, _| {
                style.border_color(rgb(theme.tokens().accent))
            })
            .on_drop(cx.listener(move |this, drag: &BlockDrag, _, cx| {
                if drag.owner == cx.entity_id() {
                    this.move_block(drag.id, Some(id), cx);
                }
            }))
            .when(!self.preview, |row| {
                row.on_hover(cx.listener(move |this, hovered, _, cx| {
                    if *hovered {
                        this.hovered = Some(id);
                    } else if this.hovered == Some(id) {
                        this.hovered = None;
                    }
                    cx.notify();
                }))
            })
            .when(!self.preview && !self.views.contains_key(&id), |row| {
                row.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(idx) = this.index(id) {
                            let block = this.render_blocks[&this.blocks[idx].id].clone();
                            this.ensure_block_view(&block, cx);
                            this.active = Some(id);
                            this.pending_focus = Some(id);
                            cx.notify();
                        }
                    }),
                )
            })
            .when(!self.embedded_preview, |row| row.child(handle))
            .child(content);
        if self.menu == Some(id) {
            row = row.child(
                deferred(
                    div()
                        .absolute()
                        .top(px(30.))
                        .left_0()
                        .child(gpui::anchored().child(self.popup(id, false, cx))),
                )
                .with_priority(30),
            );
        }
        if self.slash == Some(id) {
            row = row.child(
                deferred(
                    div()
                        .absolute()
                        .top(px(30.))
                        .left_0()
                        .child(gpui::anchored().child(self.popup(id, true, cx))),
                )
                .with_priority(30),
            );
        }
        row
    }

    fn render_floating_toc_header(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let query = self.toc_filter.read(cx).value().trim().to_lowercase();
        let first_match = toc_items
            .iter()
            .find(|(_, _, _, label)| query.is_empty() || label.to_lowercase().contains(&query))
            .map(|(id, _, idx, _)| (*id, *idx));
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .mb_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.render_toc_filter_input(first_match, cx)),
            )
            .child(self.render_floating_toc_pin(cx).flex_shrink_0())
    }

    fn render_floating_toc_list(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        active_heading: Option<u64>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let p = theme.palette();
        let muted_bar = theme.tokens().border_strong;
        let secondary_text = theme.tokens().text_secondary;
        let query = self.toc_filter.read(cx).value().trim().to_lowercase();
        let filtered: Vec<_> = toc_items
            .iter()
            .filter(|(_, _, _, label)| query.is_empty() || label.to_lowercase().contains(&query))
            .collect();
        let mut list = div()
            .id("document-floating-toc-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.));
        for (id, level, index, label) in filtered {
            let (id, level, index) = (*id, *level, *index);
            let is_active = active_heading == Some(id);
            let is_collapsed = self.collapsed_headings.contains(&id);
            list = list.child(
                div()
                    .id(("floating-toc-item", id as usize))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.jump_to_toc_block(id, index, cx);
                    }))
                    .child(
                        div()
                            .w(px(18.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .child(
                                div()
                                    .w(px(if is_active { 16. } else { 12. }))
                                    .h(px(if is_active { 3. } else { 2. }))
                                    .rounded(px(2.))
                                    .bg(rgb(if is_active { p.accent } else { muted_bar })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px((level.saturating_sub(1) as f32) * 12.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .when(is_collapsed, |row| {
                                row.child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(rgb(p.text_muted))
                                        .child("▸"),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .when(level == 1 || is_active, |t| {
                                        t.font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .text_color(rgb(if is_active || level == 1 {
                                        p.text
                                    } else {
                                        secondary_text
                                    }))
                                    .child(label.clone()),
                            ),
                    ),
            );
        }
        list
    }

    fn render_floating_toc_pin(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let p = self.theme.palette();
        let pinned = self.toc_pinned;
        div()
            .id("document-floating-toc-pin")
            .debug_selector(|| "document-floating-toc-pin".into())
            .size(px(24.))
            .rounded(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.surface_subtle)))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.toc_pinned = !this.toc_pinned;
                this.toc_hovered = false;
                this.toc_anim_version = this.toc_anim_version.wrapping_add(1);
                cx.notify();
            }))
            .child(Icon::Pin.render(14.).text_color(rgb(if pinned {
                p.accent
            } else {
                p.text_muted
            })))
    }

    fn render_floating_toc_docked(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        active_heading: Option<u64>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let docked = div()
            .id("document-floating-toc-docked")
            .debug_selector(|| "document-floating-toc-docked".into())
            .w(px(240.))
            .flex_shrink_0()
            .h_full()
            .overflow_hidden()
            .pt(px(28.))
            .pb(px(16.))
            .px(px(12.))
            .flex()
            .flex_col()
            .child(self.render_floating_toc_header(toc_items, cx))
            .child(self.render_floating_toc_list(toc_items, active_heading, cx));
        if self.toc_anim_version > 0 && !cx.reduce_motion() {
            docked
                .with_animation(
                    SharedString::from(format!("document-toc-docked:{}", self.toc_anim_version)),
                    Animation::new(Duration::from_millis(220))
                        .with_easing(|delta| 1. - (1. - delta).powi(3)),
                    |el, delta| {
                        el.w(px(180. + 60. * delta))
                            .ml(px(-12. * (1. - delta)))
                            .mt(px(-10. * (1. - delta)))
                            .opacity(0.35 + 0.65 * delta)
                    },
                )
                .into_any_element()
        } else {
            docked.into_any_element()
        }
    }

    fn render_floating_toc(
        &self,
        toc_items: &[(u64, u8, usize, SharedString)],
        active_heading: Option<u64>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let p = theme.palette();
        let animate = self.toc_anim_version > 0 && !cx.reduce_motion();
        let muted_bar = theme.tokens().border_strong;
        let body = if self.toc_hovered {
            let popover = div()
                .id("document-floating-toc-popover")
                .debug_selector(|| "document-floating-toc-popover".into())
                .relative()
                .w(px(252.))
                .max_h(px(420.))
                .overflow_hidden()
                .p(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .shadow_lg()
                .flex()
                .flex_col()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.render_floating_toc_header(toc_items, cx))
                .child(self.render_floating_toc_list(toc_items, active_heading, cx));
            if animate {
                popover
                    .with_animation(
                        SharedString::from(format!(
                            "document-toc-popover:{}",
                            self.toc_anim_version
                        )),
                        Animation::new(Duration::from_millis(200))
                            .with_easing(|delta| 1. - (1. - delta).powi(3)),
                        |el, delta| {
                            el.max_h(px(160. + 260. * delta))
                                .ml(px(-6. * (1. - delta)))
                                .mt(px(-4. * (1. - delta)))
                                .opacity(0.25 + 0.75 * delta)
                        },
                    )
                    .into_any_element()
            } else {
                popover.into_any_element()
            }
        } else {
            let mut rail = div()
                .id("document-floating-toc-rail")
                .debug_selector(|| "document-floating-toc-rail".into())
                .px(px(10.))
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .max_h(px(360.))
                .overflow_hidden()
                .cursor_pointer();
            let active_ix = active_heading
                .and_then(|aid| toc_items.iter().position(|(id, _, _, _)| *id == aid));
            let window =
                floating_toc_rail_window(toc_items.len(), active_ix, FLOATING_TOC_RAIL_MAX_BARS);
            for (bar_ix, (id, level, _, _)) in toc_items[window].iter().enumerate() {
                let is_active = active_heading == Some(*id);
                let width = match (*level, is_active) {
                    (1, true) => 18.,
                    (1, false) => 16.,
                    (2, true) => 14.,
                    (2, false) => 12.,
                    (3, true) => 11.,
                    (3, false) => 9.,
                    (_, true) => 9.,
                    (_, false) => 7.,
                };
                rail = rail.child(
                    div()
                        .when(bar_ix == 0, |bar| {
                            bar.debug_selector(|| "document-floating-toc-rail-bar".into())
                        })
                        .flex_shrink_0()
                        .w(px(width))
                        .h(px(if is_active { 3. } else { 2. }))
                        .rounded(px(2.))
                        .bg(rgb(if is_active { p.accent } else { muted_bar })),
                );
            }
            if animate {
                rail.with_animation(
                    SharedString::from(format!("document-toc-rail:{}", self.toc_anim_version)),
                    Animation::new(Duration::from_millis(180))
                        .with_easing(|delta| 1. - (1. - delta).powi(3)),
                    |el, delta| {
                        el.ml(px(10. * (1. - delta)))
                            .mt(px(6. * (1. - delta)))
                            .opacity(0.35 + 0.65 * delta)
                    },
                )
                .into_any_element()
            } else {
                rail.into_any_element()
            }
        };
        div()
            .id("document-floating-toc")
            .debug_selector(|| "document-floating-toc".into())
            .absolute()
            .top(px(16.))
            .left(px(12.))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.toc_hovered != *hovered {
                    this.toc_hovered = *hovered;
                    this.toc_anim_version = this.toc_anim_version.wrapping_add(1);
                    cx.notify();
                }
            }))
            .child(body)
    }

    #[inline(never)]
    fn render_document(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        // new() builds the initial child entities before the builder can set a
        // theme. Synchronize those existing views once, before their first paint.
        if self.applied_theme != theme {
            self.set_theme(theme, cx);
        }
        self.ensure_views(cx);
        if self.focus_root {
            window.focus(&self.focus, cx);
            self.focus_root = false;
        }
        if let Some(id) = self.pending_focus.take()
            && let Some(view) = self.views.get(&id)
        {
            if view.mode.1 {
                window.focus(&self.focus, cx);
            } else {
                let leaf = self.pending_leaf.take().unwrap_or(0);
                let editor = view
                    .inline
                    .get(leaf)
                    .or_else(|| view.inline.first())
                    .unwrap_or(&view.source);
                window.focus(&editor.focus_handle(cx), cx);
            }
        }
        let mut toc = div()
            .w(px(185.))
            .flex_shrink_0()
            .overflow_hidden()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(11.))
            .text_color(rgb(theme.tokens().text_muted))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("目录"))
                    .child(
                        div()
                            .id("document-collapse-toc")
                            .debug_selector(|| "document-collapse-toc".into())
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .text_size(px(16.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgba(0x78788012)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toc_collapsed = true;
                                this.toc_anim_version = this.toc_anim_version.wrapping_add(1);
                                cx.notify();
                            }))
                            .child("«"),
                    ),
            );
        let paint_offset = self.scroll.offset();
        let document = cx.entity();
        let mut paper = div()
            .on_children_prepainted(move |_, _, cx| {
                document.update(cx, |this, cx| {
                    let width = this.scroll.bounds().size.width;
                    if this.layout_width != width {
                        this.layout_width = width;
                        this.layout_measure_passes = 2;
                    }
                    // Content height is only known after layout, so the tail
                    // follow lands here rather than in the sync call.
                    if this.tail_follow_pending {
                        this.tail_follow_pending = false;
                        this.scroll.scroll_to_bottom();
                    }
                    if this.layout_measure_passes > 0 {
                        this.layout_measure_passes -= 1;
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    } else if this.scroll.offset() != paint_offset {
                        let id = cx.entity_id();
                        cx.defer(move |cx| cx.notify(id));
                    }
                });
            })
            .id("document-paper")
            .debug_selector(|| "document-paper".into())
            .min_w_0()
            .when(!self.embedded_preview, |paper| {
                paper
                    .flex_1()
                    .w(px(0.))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .chain_scroll_y(&self.scroll)
                    .pt(px(if self.scrollable_preview { 8. } else { 32. }))
                    .pb(px(if self.scrollable_preview { 8. } else { 32. }))
            })
            .when(self.embedded_preview, |paper| {
                paper.w_full().flex_shrink_0()
            })
            .text_size(px(14.))
            .line_height(px(24.))
            .text_color(rgb(theme.tokens().text))
            .flex()
            .flex_col()
            .gap(px(12.))
            .bg(if self.embedded_preview || self.scrollable_preview {
                rgba(0x00000000)
            } else {
                rgb(theme.palette().surface)
            });
        if let Some(title) = &self.title {
            let mut heading = div()
                .w_full()
                .when_some(self.content_width.max_width(), |h, w| h.max_w(px(w)))
                .mx_auto()
                .when(!self.embedded_preview, |h| h.pl(px(54.)).pr_5())
                .mb_4()
                .h(px(48.))
                .flex_shrink_0()
                .font_weight(FontWeight::BOLD)
                .text_size(px(28.))
                .text_color(rgb(self.theme.palette().text));
            if self.preview || !self.title_editable {
                let title: SharedString = if title.is_empty() {
                    "未命名文档".into()
                } else {
                    title.clone()
                };
                heading = heading.child(self.highlighted_text(title));
            } else {
                heading = heading.child(self.title_input.clone());
            }
            paper = paper.child(heading);
        }
        let blocks: Vec<_> = self
            .blocks
            .iter()
            .map(|block| self.render_blocks[&block.id].clone())
            .collect();
        let mut has_headings = false;
        let mut toc_items = Vec::new();
        let mut first_heading = None;
        let mut active_heading = None;
        let collect_toc = self.toc_style == DocumentTocStyle::Floating || !self.toc_collapsed;
        self.rendered_blocks.clear();
        let viewport = self.scroll.bounds();
        let offset = self.scroll.offset().y;
        let title_offset = usize::from(self.title.is_some());
        let can_clip = !self.embedded_preview
            && self.layout_measure_passes == 0
            && viewport.size.height > px(0.);
        let selected_blocks = self
            .ordered_selection()
            .and_then(|(start, end)| Some((self.index(start.block)?, self.index(end.block)?)));
        let hidden_flags = self.hidden_block_flags();
        let mut visible_slot = 0usize;
        for (index, block) in blocks.iter().enumerate() {
            let id = block.id;
            let kind = block.kind();
            let is_hidden = hidden_flags.get(index).copied().unwrap_or(false);
            let bounds = if is_hidden {
                None
            } else {
                self.scroll.bounds_for_item(visible_slot + title_offset)
            };
            if let DocumentBlockKind::Heading(level) = kind {
                has_headings = true;
                first_heading.get_or_insert(id);
                if bounds.is_some_and(|b| b.top() + offset <= viewport.top() + px(48.)) {
                    active_heading = Some(id);
                }
                if collect_toc {
                    toc_items.push((id, level, index, block.label.clone()));
                }
            }
            if is_hidden {
                continue;
            }
            visible_slot += 1;
            let nearby = bounds.is_none_or(|bounds| {
                bounds.bottom() + offset >= viewport.top() - px(500.)
                    && bounds.top() + offset <= viewport.bottom() + px(500.)
            });
            if can_clip
                && !nearby
                && self.active != Some(id)
                && self.menu != Some(id)
                && self.slash != Some(id)
                && self.reveal_block != Some(id)
            {
                // Preserve exact measured height and child order for scroll and TOC anchors.
                paper = paper.child(
                    div()
                        .id(("document-block", id as usize))
                        .w_full()
                        .h(bounds.unwrap().size.height)
                        .flex_shrink_0(),
                );
                continue;
            }
            if can_clip {
                self.ensure_block_view(block, cx);
            }
            paper = paper.child(self.render_block(block, index, selected_blocks, cx));
        }
        let active_heading = active_heading.or(first_heading);
        if self.toc_style == DocumentTocStyle::Classic && !self.toc_collapsed {
            let query = self.toc_filter.read(cx).value().trim().to_lowercase();
            let classic_items: Vec<_> = toc_items
                .iter()
                .filter(|(_, _, _, label)| query.is_empty() || label.to_lowercase().contains(&query))
                .cloned()
                .collect();
            let first_match = classic_items.first().map(|(id, _, idx, _)| (*id, *idx));
            toc = toc
                .child(self.render_toc_filter_input(first_match, cx))
                .child(
                    gpui::uniform_list(
                        "document-toc-items",
                        classic_items.len(),
                        cx.processor(move |this, range: Range<usize>, _, cx| {
                            range
                                .map(|item| {
                                    let (id, level, index, label) = &classic_items[item];
                                    let (id, level, index) = (*id, *level, *index);
                                    let collapsed = this.collapsed_headings.contains(&id);
                                    div()
                                        .id(("toc", id as usize))
                                        .w_full()
                                        .h(px(24.))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .pl(px((level.saturating_sub(1) as f32) * 10.))
                                        .pr(px(4.))
                                        .overflow_hidden()
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(rgba(0x78788010)))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.jump_to_toc_block(id, index, cx);
                                        }))
                                        .when(collapsed, |row| {
                                            row.child(div().text_size(px(10.)).child("▸"))
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(label.clone()),
                                        )
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .flex_1()
                    .min_h_0(),
                );
        }
        self.reveal_block = None;
        let last = self.blocks.last().map(|b| b.id).unwrap_or(0);
        paper = paper.when(!self.preview, |paper| {
            paper.child(
                div()
                    .id("append-document-block")
                    .when_some(self.content_width.max_width(), |el, w| el.max_w(px(w)))
                    .w_full()
                    .mx_auto()
                    .pl(px(54.))
                    .pr_5()
                    .py_3()
                    .text_color(rgb(theme.tokens().text_muted))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .on_drop(cx.listener(|this, drag: &BlockDrag, _, cx| {
                        if !this.preview && drag.owner == cx.entity_id() {
                            this.move_block(drag.id, None, cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.preview {
                            this.insert_after(last, "", cx);
                        }
                    }))
                    .child("＋ 添加块"),
            )
        });
        if self.scrollable_preview {
            return div()
                .id("glass-document-scroll-preview")
                .debug_selector(|| "glass-document-scroll-preview".into())
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .child(paper);
        }
        if self.embedded_preview {
            return div()
                .id("glass-document-preview")
                .debug_selector(|| "glass-document-preview".into())
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .child(paper);
        }
        div()
            .size_full()
            .min_w_0()
            .overflow_hidden()
            .when(self.rounded_corners, |root| root.rounded(px(12.)))
            .flex()
            .flex_col()
            .bg(if theme.is_dark() {
                rgba(0x00000000)
            } else {
                rgb(theme.palette().canvas)
            })
            .id("glass-document-editor")
            .key_context("GlassDocumentEditor")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::selection_key))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    if !event.modifiers.shift {
                        this.clear_selection(cx);
                    }
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.context_menu = Some((event.position, None));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(Self::selection_move))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::selection_up))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::selection_up))
            .on_action(cx.listener(|this, _: &DocumentUndo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &DocumentRedo, _, cx| this.redo(cx)))
            .child(
                div()
                    .flex_1()
                    .h(px(0.))
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .relative()
                    .when(
                        self.toc_style == DocumentTocStyle::Classic
                            && !self.toc_collapsed
                            && has_headings,
                        |row| {
                            if self.toc_anim_version > 0 && !cx.reduce_motion() {
                                row.child(
                                    toc.with_animation(
                                        SharedString::from(format!(
                                            "document-toc-classic:{}",
                                            self.toc_anim_version
                                        )),
                                        Animation::new(Duration::from_millis(200))
                                            .with_easing(|delta| 1. - (1. - delta).powi(3)),
                                        |el, delta| {
                                            el.w(px(145. + 40. * delta))
                                                .ml(px(-10. * (1. - delta)))
                                                .opacity(0.35 + 0.65 * delta)
                                        },
                                    ),
                                )
                            } else {
                                row.child(toc)
                            }
                        },
                    )
                    .when(
                        self.toc_style == DocumentTocStyle::Floating
                            && self.toc_pinned
                            && has_headings,
                        |row| {
                            row.child(self.render_floating_toc_docked(
                                &toc_items,
                                active_heading,
                                cx,
                            ))
                        },
                    )
                    .child(paper)
                    .when(
                        self.toc_style == DocumentTocStyle::Classic
                            && self.toc_collapsed
                            && has_headings,
                        |row| {
                            row.child(
                                div()
                                    .id("document-expand-toc")
                                    .debug_selector(|| "document-expand-toc".into())
                                    .absolute()
                                    .top(px(8.))
                                    .left(px(8.))
                                    .px_2()
                                    .py_1()
                                    .rounded(px(5.))
                                    .bg(rgb(self.theme.palette().canvas))
                                    .text_size(px(11.))
                                    .text_color(rgb(theme.tokens().text_muted))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(rgba(0x78788012)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toc_collapsed = false;
                                        this.toc_anim_version =
                                            this.toc_anim_version.wrapping_add(1);
                                        cx.notify();
                                    }))
                                    .child("» 目录"),
                            )
                        },
                    )
                    .when(
                        self.toc_style == DocumentTocStyle::Floating
                            && !self.toc_pinned
                            && has_headings,
                        |row| row.child(self.render_floating_toc(&toc_items, active_heading, cx)),
                    )
                    .children(self.render_back_to_top(cx)),
            )
            .when(self.status_bar_visible, |editor| {
                let status = self
                    .status_message
                    .as_ref()
                    .filter(|msg| !msg.is_empty())
                    .cloned();
                editor.child(
                    div()
                        .h(px(28.))
                        .flex_shrink_0()
                        .px_4()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(10.))
                        .text_color(rgb(theme.tokens().text_muted))
                        .child(format!("{} 个块", self.blocks.len()))
                        .child(div().flex_1())
                        .when_some(status, |bar, message| {
                            bar.child(
                                div()
                                    .min_w_0()
                                    .max_w(px(300.))
                                    .text_ellipsis()
                                    .child(message),
                            )
                            .child("·")
                        })
                        .child(format!("{} 字符 · UTF-8 · Markdown", self.character_count)),
                )
            })
            .children(self.render_preview_context_menu(cx))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn extract_callout_handles_split_pulldown_cmark_text_runs() {
        use super::*;
        let nodes = md::nodes(
            "> [!DECISION] 核心结论\n> 在这里补充说明或引用依据。\n>\n> - [doc](https://example.com)",
        );
        let Some(Node::Element(Tag::BlockQuote(_), children)) = nodes.first() else {
            panic!("expected blockquote node");
        };
        let (header, body, evidence) = extract_callout(children).expect("expected callout");
        assert_eq!(header.kind, super::super::CalloutKind::Decision);
        assert_eq!(header.title, "核心结论");
        assert_eq!(header.collapsible, None);
        assert_eq!(plain(&body), "在这里补充说明或引用依据。");
        assert_eq!(
            evidence,
            vec![("doc".to_owned(), "https://example.com".to_owned())]
        );
    }

    #[test]
    fn detects_inline_math_in_direct_and_nested_nodes() {
        use super::*;
        let plain_nodes = md::nodes("普通文本与 `code` 片段。");
        assert!(!nodes_contain_math(&plain_nodes));

        let direct = md::nodes(r"行内示例: $\frac{a+b}{2}$ 与 $\sqrt{x^2+y^2}$。");
        assert!(nodes_contain_math(&direct));

        let nested = md::nodes(r"重点公式 **$x^2 + y^2$**。");
        assert!(nodes_contain_math(&nested));

        // Shell/template placeholders across lines must not be misparsed as inline math.
        let template_nodes = md::nodes(
            "首屏 name=${keyword}、owner_id=${owner_id}\n续页 page_token=${next_page_token}\n时间 active_start_time=${G1_last_active_time}",
        );
        assert!(!nodes_contain_math(&template_nodes));
        let rendered_plain = plain(&template_nodes);
        assert!(rendered_plain.contains("${keyword}"));
        assert!(rendered_plain.contains("${owner_id}"));
        assert!(rendered_plain.contains("${next_page_token}"));
    }

    #[test]
    fn yaml_frontmatter_parses_as_metadata_block_instead_of_heading() {
        use super::*;
        let source = "---\ntflow: api-testcase\nstatus: approved\n---\n\n# 标题\n\n正文";
        let blocks = md::split(source);
        assert_eq!(blocks.len(), 3);
        assert_eq!(md::kind(&blocks[0]), DocumentBlockKind::Other);
        assert_eq!(md::kind(&blocks[1]), DocumentBlockKind::Heading(1));
        assert_eq!(md::kind(&blocks[2]), DocumentBlockKind::Paragraph);
        let parsed_nodes = md::nodes(&blocks[0]);
        assert!(matches!(
            parsed_nodes.as_slice(),
            [md::Node::Element(Tag::MetadataBlock(_), _)]
        ));
    }

    #[gpui::test]
    fn heading_folding_toggles_sections_and_supports_collapse_and_expand_all(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let source = "\
# 第一章

导语

## 第一节

### 细节 A

正文 A

### 细节 B

正文 B

## 第二节

正文 2";
        let (document, window) = cx.add_window_view(|_, cx| DocumentEditor::new(cx, source));
        document.update(window, |editor, cx| {
            // Blocks: 0:#第一章, 1:导语, 2:##第一节, 3:###细节A, 4:正文A, 5:###细节B, 6:正文B, 7:##第二节, 8:正文2
            assert_eq!(editor.blocks.len(), 9);
            assert!(editor.has_foldable_headings());
            assert_eq!(editor.heading_child_count(3), 1); // ### 细节 A -> 正文 A
            assert_eq!(editor.heading_child_count(2), 4); // ## 第一节 -> 3,4,5,6

            // Collapse ### 细节 A (index 3)
            let h3_a = editor.blocks[3].id;
            editor.toggle_heading_collapse(h3_a, cx);
            let flags = editor.hidden_block_flags();
            assert!(!flags[3]);
            assert!(flags[4]);
            assert!(!flags[5]);

            // Collapse all headings -> only top-level # 第一章 remains visible.
            editor.collapse_all_headings(cx);
            let all_collapsed = editor.hidden_block_flags();
            assert!(!all_collapsed[0]);
            assert!(all_collapsed[1..].iter().all(|&h| h));

            // Jumping to ### 细节 B (index 5) expands its ancestors (# 第一章 and ## 第一节).
            editor.expand_ancestors_of(5);
            let after_jump = editor.hidden_block_flags();
            assert!(!after_jump[0]);
            assert!(!after_jump[2]);
            assert!(!after_jump[5]);

            // Expand all restores every block.
            editor.expand_all_headings(cx);
            assert!(editor.hidden_block_flags().iter().all(|&h| !h));
        });
    }
    #[gpui::test]
    fn file_preview_mounts_only_nearby_blocks_and_keeps_its_scroll_anchor(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let text = (0..2_000)
            .map(|index| {
                format!(
                    "## Section {index}\n\n{}",
                    "Wrapping text. ".repeat(index % 10 + 2)
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let parsed = PreparedFilePreview::parse(&text);
        let (document, window) =
            cx.add_window_view(|_, cx| DocumentEditor::file_preview(cx, parsed));
        window.simulate_resize(gpui::size(px(700.), px(500.)));
        window.run_until_parked();
        let list = document.read_with(window, |document, _| {
            assert_eq!(document.blocks.len(), 4_000);
            assert!(document.views.contains_key(&1));
            assert!(
                document.views.len() < 80,
                "{} mounted blocks",
                document.views.len()
            );
            document.file_preview_list.as_ref().unwrap().clone()
        });
        document.update(window, |_, cx| {
            list.scroll_to(gpui::ListOffset {
                item_ix: 2_000,
                offset_in_item: px(6.),
            });
            cx.notify();
        });
        window.run_until_parked();
        document.read_with(window, |document, _| {
            assert!(document.views.contains_key(&2_001));
            assert!(document.views.len() < 100);
        });
        let before = list.logical_scroll_top();
        window.simulate_resize(gpui::size(px(440.), px(500.)));
        window.run_until_parked();
        let after = list.logical_scroll_top();
        assert_eq!(after.item_ix, before.item_ix);
        assert_eq!(after.offset_in_item, before.offset_in_item);
    }

    #[gpui::test]
    fn nested_skill_lists_render_without_exhausting_the_ui_stack(cx: &mut gpui::TestAppContext) {
        use super::*;
        let nested = (0..6)
            .map(|depth| {
                format!(
                    "{}- Level {depth} with **text** and `code`",
                    "    ".repeat(depth)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let markdown = format!(
            "# Development guide\n\n{nested}\n\n| Kind | Value |\n| --- | --- |\n| List | Nested |\n\n```rust\nfn example() {{}}\n```"
        );
        let (document, window) =
            cx.add_window_view(|_, cx| DocumentEditor::new(cx, &markdown).scrollable_preview());
        window.run_until_parked();
        document.read_with(window, |editor, _| {
            assert!(editor.markdown().contains("Level 5"));
            assert!(editor.rendered_blocks.contains(&editor.blocks[1].id));
        });
        window.simulate_resize(gpui::size(px(700.), px(500.)));
        window.run_until_parked();
    }

    #[gpui::test]
    fn bounded_read_only_preview_culls_long_thinking_and_keeps_all_content(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let text = (0..150)
            .map(|index| format!("Paragraph {index} with **reasoning** and details."))
            .collect::<Vec<_>>()
            .join("\n\n");
        let (document, window) =
            cx.add_window_view(|_, cx| DocumentEditor::new(cx, &text).scrollable_preview());
        window.run_until_parked();
        document.update(window, |editor, cx| {
            assert!(editor.preview);
            assert!(editor.rendered_blocks.len() < editor.blocks.len() / 2);
            assert!(editor.scroll.max_offset().y > px(0.));
            editor.scroll.scroll_to_bottom();
            cx.notify();
        });
        window.run_until_parked();
        document.update(window, |editor, _| {
            assert!(editor.rendered_blocks.len() < editor.blocks.len() / 2);
            assert!(
                editor
                    .rendered_blocks
                    .contains(&editor.blocks.last().unwrap().id)
            );
            assert_eq!(editor.blocks.len(), 150);
        });
    }
    #[gpui::test]
    fn streaming_preview_follows_the_newest_paragraph_until_the_reader_scrolls_up(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        struct Bounded(Entity<DocumentEditor>);
        impl Render for Bounded {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(600.)).h(px(240.)).child(self.0.clone())
            }
        }
        let paragraphs = |count: usize| {
            (0..count)
                .map(|index| format!("Paragraph {index} with **reasoning** and details."))
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        let (preview, window) = cx.add_window_view(|_, cx| {
            Bounded(cx.new(|cx| {
                DocumentEditor::new(cx, &paragraphs(4))
                    .scrollable_preview()
                    .follow_preview_tail()
            }))
        });
        window.simulate_resize(gpui::size(px(700.), px(400.)));
        window.run_until_parked();
        let document = preview.read_with(window, |preview, _| preview.0.clone());
        for count in [12, 24, 36] {
            document.update(window, |editor, cx| {
                editor.sync_preview_markdown(paragraphs(count), cx);
            });
            window.run_until_parked();
            document.read_with(window, |editor, _| {
                assert!(
                    editor.scroll.max_offset().y > px(0.),
                    "content must overflow"
                );
                assert!(
                    editor.scroll.max_offset().y + editor.scroll.offset().y <= px(2.),
                    "streaming must keep the newest paragraph visible"
                );
            });
        }
        // Scrolling up detaches the tail follow instead of yanking the reader back.
        document.update(window, |editor, cx| {
            editor.scroll.set_offset(gpui::point(px(0.), px(-40.)));
            editor.sync_preview_markdown(paragraphs(48), cx);
        });
        window.run_until_parked();
        document.read_with(window, |editor, _| {
            assert!(
                editor.scroll.max_offset().y + editor.scroll.offset().y > px(2.),
                "a reader who scrolled up must stay put"
            );
        });
        // Returning to the end resumes following the newest line.
        document.update(window, |editor, cx| {
            editor.scroll.scroll_to_bottom();
            editor.sync_preview_markdown(paragraphs(60), cx);
        });
        window.run_until_parked();
        document.read_with(window, |editor, _| {
            assert!(editor.scroll.max_offset().y + editor.scroll.offset().y <= px(2.));
        });
    }

    #[gpui::test]
    fn read_only_preview_does_not_track_editing_hover(cx: &mut gpui::TestAppContext) {
        use super::*;
        let (document, window) = cx.add_window_view(|_, cx| {
            DocumentEditor::new(cx, "# Skill\n\nRead **instructions**.").scrollable_preview()
        });
        window.run_until_parked();
        let heading = document.read_with(window, |editor, _| {
            editor.scroll.bounds_for_item(0).unwrap()
        });
        window.simulate_event(gpui::MouseMoveEvent {
            position: heading.center(),
            ..Default::default()
        });
        window.run_until_parked();
        document.read_with(window, |editor, _| assert!(editor.hovered.is_none()));
    }

    #[gpui::test]
    fn embedded_markdown_uses_content_height_and_hides_document_chrome(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let (document, window) = cx.add_window_view(|_, cx| {
            DocumentEditor::new(cx, "# Heading\n\n**bold** and `code`\n\n- first\n- second")
                .embedded_preview()
        });
        window.run_until_parked();
        assert!(window.debug_bounds("glass-document-preview").is_some());
        assert!(window.debug_bounds("document-expand-toc").is_none());
        assert!(window.debug_bounds("append-document-block").is_none());
        let paper = window.debug_bounds("document-paper").unwrap();
        assert!(paper.size.height > px(50.) && paper.size.height < px(400.));
        document.update(window, |editor, _| {
            assert!(editor.is_preview());
            assert_eq!(editor.rendered_blocks.len(), editor.blocks.len());
            assert_eq!(editor.scroll.max_offset().y, px(0.));
        });
    }

    #[gpui::test]
    fn streamed_preview_reuses_completed_blocks_and_the_growing_rich_text(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let (document, window) = cx.add_window_view(|_, cx| {
            DocumentEditor::new(
                cx,
                "固定段落\n\n正在检查 [`src/main.rs`](glint-preview:test)",
            )
            .embedded_preview()
        });
        window.run_until_parked();
        let (blocks, first, growing) = document.read_with(window, |editor, _| {
            (
                editor
                    .blocks
                    .iter()
                    .map(|block| block.id)
                    .collect::<Vec<_>>(),
                editor.views[&editor.blocks[0].id].inline[0].entity_id(),
                editor.views[&editor.blocks[1].id].inline[0].entity_id(),
            )
        });
        for text in [
            "固定段落\n\n正在检查 [`src/main.rs`](glint-preview:test)，继续输出中文",
            "固定段落\n\n正在检查 [`src/main.rs`](glint-preview:test)，继续输出中文 **结果**\n\n```rust\nfn main() {",
            "固定段落\n\n正在检查 [`src/main.rs`](glint-preview:test)，继续输出中文 **结果**\n\n```rust\nfn main() {}\n```",
        ] {
            document.update(window, |editor, cx| editor.sync_preview_markdown(text, cx));
            window.run_until_parked();
            document.read_with(window, |editor, cx| {
                assert_eq!(editor.blocks[0].id, blocks[0]);
                assert_eq!(editor.blocks[1].id, blocks[1]);
                assert_eq!(editor.views[&blocks[0]].inline[0].entity_id(), first);
                assert_eq!(editor.views[&blocks[1]].inline[0].entity_id(), growing);
                assert!(
                    editor.views[&blocks[1]].inline[0]
                        .read(cx)
                        .content()
                        .contains("继续输出中文")
                );
            });
        }
    }

    #[gpui::test]
    fn block_popup_scroll_does_not_scroll_the_document(cx: &mut gpui::TestAppContext) {
        use super::*;
        let markdown = (0..80)
            .map(|i| format!("正文 {i}"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let (document, window) = cx.add_window_view(|_, cx| DocumentEditor::new(cx, &markdown));
        document.update(window, |editor, cx| {
            editor.menu = Some(editor.blocks[0].id);
            cx.notify();
        });
        window.run_until_parked();
        let popup = window.debug_bounds("document-block-popup").unwrap();
        let before = window.debug_bounds("document-block-action-edit").unwrap();
        let parent_offset = document.update(window, |editor, _| {
            assert!(editor.scroll.max_offset().y > px(0.));
            editor.scroll.offset()
        });
        for delta in [-80., -10000., -10000., 10000., 10000.] {
            window.simulate_event(gpui::ScrollWheelEvent {
                position: popup.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(delta))),
                ..Default::default()
            });
            window.run_until_parked();
            document.update(window, |editor, _| {
                assert_eq!(editor.scroll.offset(), parent_offset)
            });
            if delta == -80. {
                let after = window.debug_bounds("document-block-action-edit").unwrap();
                assert!(
                    after.top() < before.top(),
                    "menu must scroll: {before:?} -> {after:?}"
                );
            }
        }
    }

    #[gpui::test]
    fn unordered_continuations_align_with_numbered_items(cx: &mut gpui::TestAppContext) {
        use super::*;
        let markdown = "1. 先检查事件来源\n2. 再确认目标接口\n   - 验证鉴权\n   - 检查响应";
        let (document, window) = cx.add_window_view(|_, cx| DocumentEditor::new(cx, markdown));
        for preview in [false, true] {
            document.update(window, |editor, cx| editor.set_preview(preview, cx));
            window.run_until_parked();
            let number = window.debug_bounds("list-number-marker").unwrap();
            let bullet = window.debug_bounds("list-bullet-marker").unwrap();
            let number_text = window.debug_bounds("list-number-content").unwrap();
            let bullet_text = window.debug_bounds("list-bullet-content").unwrap();
            assert!(
                (number.left() - bullet.left()).abs() < px(1.),
                "number={number:?} bullet={bullet:?}"
            );
            assert!(
                (number_text.left() - bullet_text.left()).abs() < px(1.),
                "number={number_text:?} bullet={bullet_text:?}"
            );
            document.update(window, |editor, _| assert_eq!(editor.markdown(), markdown));
        }
    }

    #[cfg(feature = "mermaid")]
    #[gpui::test]
    fn mermaid_rendering_reserves_space_before_following_headings(cx: &mut gpui::TestAppContext) {
        use super::*;
        let source = "flowchart LR\n A[编写文档] --> B{包含图表}\n B --> C[完成]";
        let markdown = format!("```mermaid\n{source}\n```\n\n# 示例标题\n\n## 示例小节");
        let (document, window) = cx.add_window_view(|_, cx| DocumentEditor::new(cx, &markdown));
        window
            .executor()
            .advance_clock(std::time::Duration::from_millis(200));
        window.run_until_parked();
        for (width, preview) in [(1100., false), (500., false), (500., true), (1100., true)] {
            document.update(window, |editor, cx| editor.set_preview(preview, cx));
            window.simulate_resize(gpui::size(px(width), px(700.)));
            window.run_until_parked();
            window
                .executor()
                .advance_clock(std::time::Duration::from_millis(200));
            window.run_until_parked();
            let frame = window.debug_bounds("mermaid-frame").unwrap();
            let image = window
                .debug_bounds("mermaid-image")
                .unwrap_or_else(|| panic!("image missing: width={width} preview={preview}"));
            document.update(window, |editor, cx| {
                let diagram = editor.views[&editor.blocks[0].id].mermaid.as_ref().unwrap();
                assert!(
                    diagram.read(cx).svg().is_some(),
                    "diagram must finish rendering"
                );
                let diagram_bounds = editor.scroll.bounds_for_item(0).unwrap();
                let heading_bounds = editor.scroll.bounds_for_item(1).unwrap();
                let rendered = super::super::mermaid::render_mermaid(source, editor.theme).unwrap();
                assert!(
                    diagram_bounds.size.height >= px(rendered.height.min(480.) + 66.),
                    "diagram={diagram_bounds:?} svg height={}",
                    rendered.height
                );
                assert!(
                    heading_bounds.top() >= diagram_bounds.bottom() + px(10.),
                    "diagram={diagram_bounds:?} heading={heading_bounds:?}"
                );
                let heading_top = heading_bounds.top() + editor.scroll.offset().y;
                assert!(
                    heading_top >= frame.bottom(),
                    "frame={frame:?} heading={heading_bounds:?}"
                );
                assert!(
                    heading_top >= image.bottom(),
                    "image={image:?} heading={heading_bounds:?}"
                );
            });
        }
    }

    #[gpui::test]
    fn document_text_and_code_stay_inside_a_narrow_paper(cx: &mut gpui::TestAppContext) {
        use super::*;
        struct NarrowDocument(Entity<DocumentEditor>);
        impl Render for NarrowDocument {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(600.)).h(px(500.)).child(self.0.clone())
            }
        }
        let mut document = None;
        let (_, window) = cx.add_window_view(|_, cx| {
            let input = cx.new(|cx| DocumentEditor::new(cx,
                format!("| 第一列 | 第二列 | 第三列 | 第四列 | 第五列 |\n| --- | --- | --- | --- | --- |\n| 超长表格内容 | 内容 | 内容 | 内容 | 内容 |\n\n{}\n\n```rust\n{}\n```", "正文和 **关键词** ".repeat(100), "long_code_".repeat(100))));
            document = Some(input.clone());
            NarrowDocument(input)
        });
        document.unwrap().update(window, |editor, cx| {
            let paper = editor.scroll.bounds();
            assert!(paper.size.width <= px(600.));
            for (index, block) in editor.blocks.iter().enumerate() {
                let row = editor.scroll.bounds_for_item(index).unwrap();
                assert!(
                    row.right() <= paper.right() + px(1.),
                    "row={row:?} paper={paper:?}"
                );
                let view = &editor.views[&block.id];
                for leaf in &view.inline {
                    let (viewport, wrap, text) = leaf.read(cx).measured_widths();
                    assert!(
                        viewport <= row.size.width,
                        "viewport={viewport:?} row={row:?}"
                    );
                    assert_eq!(wrap, viewport);
                    assert!(
                        text <= viewport + px(1.),
                        "text={text:?} viewport={viewport:?}"
                    );
                }
                if block.kind() == DocumentBlockKind::Code {
                    assert!(view.source.read(cx).measured_widths().0 <= row.size.width);
                }
            }
        });
    }

    #[gpui::test]
    fn scroll_culling_keeps_heights_toc_targets_and_resize_measurements(
        cx: &mut gpui::TestAppContext,
    ) {
        use super::*;
        let markdown = (0..100)
            .map(|i| format!("## 标题 {i}\n\n正文 **关键词** {i}"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let (document, window) =
            cx.add_window_view(|_, cx| DocumentEditor::new(cx, &markdown).title("文档标题", cx));
        let (cached, height) = document.update(window, |editor, _| {
            assert_eq!(editor.layout_measure_passes, 0);
            assert!(
                editor.rendered_blocks.len() < editor.blocks.len() / 2,
                "rendered={} total={} viewport={:?} last={:?}",
                editor.rendered_blocks.len(),
                editor.blocks.len(),
                editor.scroll.bounds(),
                editor.scroll.bounds_for_item(editor.blocks.len())
            );
            (
                editor.render_blocks[&editor.blocks[0].id].clone(),
                editor.scroll.max_offset().y,
            )
        });
        document.update(window, |editor, cx| {
            let index = editor.blocks.len() / 2;
            let id = editor.blocks[index].id;
            editor.reveal_block = Some(id);
            editor.scroll.scroll_to_top_of_item(index + 1);
            cx.notify();
        });
        window.run_until_parked();
        document.update(window, |editor, _| {
            assert!(Rc::ptr_eq(
                &cached,
                &editor.render_blocks[&editor.blocks[0].id]
            ));
            assert!((editor.scroll.max_offset().y - height).abs() < px(1.));
            let index = editor.blocks.len() / 2;
            assert!(editor.rendered_blocks.contains(&editor.blocks[index].id));
            let bounds = editor.scroll.bounds_for_item(index + 1).unwrap();
            assert!(
                (bounds.top() + editor.scroll.offset().y - editor.scroll.bounds().top()).abs()
                    < px(1.)
            );
        });
        window.simulate_resize(gpui::size(px(700.), px(500.)));
        window.run_until_parked();
        document.update(window, |editor, _| {
            assert_eq!(editor.layout_measure_passes, 0);
            assert_eq!(editor.layout_width, editor.scroll.bounds().size.width);
        });
        document.update(window, |editor, cx| {
            let first = editor.blocks[0].id;
            let last = editor.blocks.last().unwrap().id;
            editor.move_block(last, Some(first), cx);
        });
        window.run_until_parked();
        document.update(window, |editor, _| {
            assert_eq!(
                editor.render_order,
                editor.blocks.iter().map(|b| b.id).collect::<Vec<_>>()
            );
        });
    }

    #[gpui::test]
    fn search_decoration_survives_mode_theme_and_document_updates(cx: &mut gpui::TestAppContext) {
        use super::*;
        let markdown = "# 关键词\n\n**关键词**和[关键词](https://example.com)\n\n```rust\n// 关键词\n```\n\n| 关键词 | 列 |\n| --- | --- |\n| 关键词 | 内容 |";
        let (document, cx) =
            cx.add_window_view(|_, cx| DocumentEditor::new(cx, markdown).title("关键词标题", cx));
        document.update(cx, |editor, cx| {
            let original = editor.markdown();
            editor.set_search_query("关键词", cx);
            assert_eq!(editor.markdown(), original);
            assert!(editor.history.is_empty());
            assert_eq!(editor.search_query(), "关键词");
            assert!(
                editor
                    .views
                    .values()
                    .any(|view| !view.cell_editors.is_empty())
            );
            for view in editor.views.values() {
                for child in std::iter::once(&view.source)
                    .chain(&view.inline)
                    .chain(&view.cell_editors)
                {
                    assert_eq!(child.read(cx).search_query(), "关键词");
                }
            }
            editor.set_preview(true, cx);
            editor.set_theme(ThemePreset::FogWhite, cx);
            editor.set_markdown("重新加载关键词", cx);
            assert_eq!(editor.search_query(), "关键词");
            for view in editor.views.values() {
                for child in std::iter::once(&view.source).chain(&view.inline) {
                    assert_eq!(child.read(cx).search_query(), "关键词");
                }
            }
        });
        cx.run_until_parked();
        document.update(cx, |editor, cx| {
            editor.set_search_query("", cx);
            assert_eq!(editor.search_query(), "");
            assert_eq!(editor.markdown(), "重新加载关键词");
            for view in editor.views.values() {
                for child in std::iter::once(&view.source).chain(&view.inline) {
                    assert_eq!(child.read(cx).search_query(), "");
                }
            }
            editor.set_preview(false, cx);
        });
        cx.run_until_parked();
    }

    use super::{
        block_leaves, continue_list_item, empty_item_paragraph, find_task_mark, list_item_line,
    };

    #[cfg(feature = "mermaid")]
    #[test]
    fn mermaid_fences_preserve_source_and_find_nested_diagrams() {
        let source = "flowchart LR\n A[开始] --> B[结束]";
        let fence = super::md::fence("mermaid", source);
        assert_eq!(
            super::md::code(&fence),
            ("mermaid".into(), source.to_owned())
        );
        let nested = "> ```Mermaid\n> flowchart LR\n> A --> B\n> ```";
        let mut sources = std::collections::HashSet::new();
        super::collect_mermaid_sources(&super::md::nodes(nested), &mut sources);
        assert!(sources.contains("flowchart LR\nA --> B\n"));
        assert!(super::Command::Mermaid.sample().contains("```mermaid"));
    }

    #[test]
    fn task_marks_locate_the_character_inside_brackets() {
        let source = "- [x] a\n- [ ] b\n\n1. [ ] c\n* [X] d\n> - [ ] e\n";
        let marks: Vec<char> = (0..5)
            .map(|i| {
                let at = find_task_mark(source, i).expect("task mark");
                source[at..].chars().next().unwrap()
            })
            .collect();
        assert_eq!(marks, vec!['x', ' ', ' ', 'X', ' ']);
        assert_eq!(find_task_mark(source, 5), None);
    }

    #[test]
    fn enter_extends_lists_with_a_new_item() {
        let (markdown, leaf) = continue_list_item("- [x] 先检查", "").unwrap();
        assert_eq!(markdown, "- [x] 先检查\n- [ ] ");
        assert_eq!(leaf, 1);
        let (markdown, _) = continue_list_item("2. 再确认", "目标接口").unwrap();
        assert_eq!(markdown, "2. 再确认\n3. 目标接口");
        let (markdown, _) = continue_list_item("- a", "").unwrap();
        assert_eq!(markdown, "- a\n- ");
        let (markdown, _) = continue_list_item("10. a", "").unwrap();
        assert_eq!(markdown, "10. a\n11. ");
        let (markdown, _) = continue_list_item("- [ ] ", "").unwrap();
        assert_eq!(markdown, "- [ ] \n- [ ] ");
        assert!(continue_list_item("正文段落", "").is_none());
    }

    #[test]
    fn bare_items_get_editable_spans_and_lines() {
        let markdown = "- [x] a\n- [ ] \n- b\n";
        let leaves = block_leaves(markdown);
        assert_eq!(leaves.len(), 3);
        assert!(leaves[1].range.is_empty());
        let (start, end) = list_item_line(markdown, leaves[1].range.start).unwrap();
        assert_eq!(&markdown[start..end], "- [ ] ");
        assert!(list_item_line(markdown, 0).is_none());
    }
    #[test]
    fn empty_items_become_paragraphs_without_losing_neighbors() {
        for marker in ["- ", "* ", "+ ", "1. ", "- [ ] ", "- [x] ", "-"] {
            assert_eq!(
                empty_item_paragraph(marker, 0),
                Some((String::new(), String::new()))
            );
            let source = format!("{marker}\n- 后面");
            assert_eq!(
                empty_item_paragraph(&source, 0),
                Some((String::new(), "- 后面".into()))
            );
            let source = format!("- 前面\n{marker}");
            assert_eq!(
                empty_item_paragraph(&source, 1),
                Some(("- 前面".into(), String::new()))
            );
        }
        assert_eq!(
            empty_item_paragraph("- 前面\n- \n- 后面", 1),
            Some(("- 前面".into(), "- 后面".into()))
        );
        assert_eq!(empty_item_paragraph("- 有文字", 0), None);
    }

    #[test]
    fn bare_bullets_remain_editable_before_and_after_typing() {
        let mut source = "- 第一项\n- \n- ".to_owned();
        assert_eq!(block_leaves(&source).len(), 3);
        let range = block_leaves(&source)[1].range.clone();
        source.replace_range(range, "中文输入");
        let leaves = block_leaves(&source);
        assert_eq!(leaves.len(), 3);
        assert_eq!(leaves[1].source, "中文输入");
        assert!(leaves[2].source.is_empty());
        source.replace_range(leaves[1].range.clone(), "");
        assert_eq!(block_leaves(&source).len(), 3);
    }

    #[test]
    fn parser_offsets_exclude_code_and_literal_task_markers() {
        let source =
            "- 外层\n  ```text\n  - [ ] 假任务\n  - \n  ```\n- [ ] 真任务\n- [x]不是任务\n- ";
        let at = find_task_mark(source, 0).unwrap();
        assert_eq!(&source[at - 1..at + 3], "[ ] ");
        assert_eq!(find_task_mark(source, 1), None);
        let leaves = block_leaves(source);
        assert_eq!(leaves.len(), 4);
        assert_eq!(leaves[2].source, "[x]不是任务");
        assert!(leaves[3].source.is_empty());
    }

    #[test]
    fn splitting_an_item_preserves_following_items() {
        let (source, leaf) = continue_list_item("- 前面\n- 中", "文\n- 后面").unwrap();
        assert_eq!(source, "- 前面\n- 中\n- 文\n- 后面");
        assert_eq!(leaf, 2);
        assert_eq!(block_leaves(&source)[leaf].source, "文");
        assert!(continue_list_item("18446744073709551615. a", "").is_none());
    }
    fn blocks(sources: &[&str]) -> Vec<super::DocumentBlock> {
        sources
            .iter()
            .enumerate()
            .map(|(index, source)| super::DocumentBlock {
                id: index as u64 + 1,
                markdown: source.to_string(),
            })
            .collect()
    }
    fn point(block: u64, leaf: usize, offset: usize) -> super::TextPoint {
        super::TextPoint {
            block,
            part: super::TextPart::Inline(leaf),
            offset,
        }
    }
    #[test]
    fn cross_block_delete_keeps_unicode_and_inline_formats() {
        let source = blocks(&["# **中文**标题", "中间段落", "后面*保留*"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 0, 6), point(3, 0, 6)).unwrap();
        assert_eq!(result.len(), 1);
        let leaf = super::block_leaves(&result[0].markdown).remove(0);
        let text = super::rich_text::RichText::parse(&leaf.source);
        assert_eq!(text.text, "中文保留");
        assert_eq!(text.slice_markdown(0..6), "**中文**");
        assert_eq!(text.slice_markdown(6..12), "*保留*");
        assert_eq!(caret, Some(point(1, 0, 6)));
        assert_eq!(source.len(), 3); // Undo stores the untouched original snapshot.
        assert!(super::delete_text_selection(&source, point(1, 0, 1), point(3, 0, 6)).is_none());
    }
    #[test]
    fn full_document_delete_leaves_one_editable_paragraph() {
        let source = blocks(&["第一段", "---", "最后段"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 0, 0), point(3, 0, 9)).unwrap();
        assert_eq!(result, blocks(&[""]));
        assert_eq!(caret, Some(point(1, 0, 0)));
    }
    #[test]
    fn cross_item_delete_keeps_unselected_list_items() {
        let source = blocks(&["- [x] abcd\n- [ ] 中间\n- [ ] efgh\n- 后面"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 0, 2), point(1, 2, 2)).unwrap();
        assert_eq!(result[0].markdown, "- [x] abgh\n- 后面");
        assert_eq!(caret, Some(point(1, 0, 2)));
    }
    #[test]
    fn empty_endpoints_and_removed_leaf_restore_a_valid_caret() {
        let source = blocks(&["", "middle", "rest"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 0, 0), point(3, 0, 2)).unwrap();
        assert_eq!(result, blocks(&["st"]));
        assert_eq!(caret, Some(point(1, 0, 0)));
        let source = blocks(&["- ab\n- \n- cd"]);
        let (result, caret) =
            super::delete_text_selection(&source, point(1, 1, 0), point(1, 2, 2)).unwrap();
        assert_eq!(result[0].markdown, "- ab");
        assert_eq!(caret, Some(point(1, 0, 2)));
    }
    #[test]
    fn deleting_across_code_keeps_the_fence_and_language() {
        let source = blocks(&["before", "```rust\nlet a = 1;\nlet b = 2;\n```", "after"]);
        let end = super::TextPoint {
            block: 2,
            part: super::TextPart::Code,
            offset: 11,
        };
        let (result, _) = super::delete_text_selection(&source, point(1, 0, 3), end).unwrap();
        assert_eq!(result.len(), 3);
        assert_eq!(result[0].markdown, "bef");
        assert_eq!(
            super::md::code(&result[1].markdown),
            ("rust".into(), "let b = 2;".into())
        );
        assert_eq!(result[2].markdown, "after");
    }
    #[test]
    fn table_endpoints_keep_unselected_cells_and_alignment() {
        let source = blocks(&["| ab | cd |\n| :--- | ---: |\n| ef | gh |", "tail"]);
        let start = super::TextPoint {
            block: 1,
            part: super::TextPart::Cell(1),
            offset: 1,
        };
        let (result, _) = super::delete_text_selection(&source, start, point(2, 0, 2)).unwrap();
        let table = super::md::table(&result[0].markdown);
        assert_eq!(table.cells, vec![vec!["ab", "c"], vec!["", ""]]);
        assert_eq!(
            table.alignment,
            vec![
                pulldown_cmark::Alignment::Left,
                pulldown_cmark::Alignment::Right
            ]
        );
        assert_eq!(result[1].markdown, "il");
        let end = super::TextPoint {
            block: 1,
            part: super::TextPart::Cell(2),
            offset: 1,
        };
        let (result, _) = super::delete_text_selection(&source, start, end).unwrap();
        assert_eq!(
            super::md::table(&result[0].markdown).cells,
            vec![vec!["ab", "c"], vec!["f", "gh"]]
        );
    }
    #[test]
    fn cross_quote_leaf_delete_keeps_quoted_continuations() {
        let source = blocks(&["> first\n> second\n>\n> third\n> fourth"]);
        let (result, _) =
            super::delete_text_selection(&source, point(1, 0, 8), point(1, 1, 2)).unwrap();
        assert_eq!(result[0].markdown, "> first  \n> seird  \n> fourth");
        assert_eq!(result[0].kind(), super::DocumentBlockKind::Quote);
    }
    #[test]
    fn source_mode_fragments_use_raw_markdown_offsets() {
        let source = blocks(&["before", "```rust\ncode\n```"]);
        let end = super::TextPoint {
            block: 2,
            part: super::TextPart::Source,
            offset: 4,
        };
        let (result, _) = super::delete_text_selection(&source, point(1, 0, 2), end).unwrap();
        assert_eq!(result[1].markdown, "ust\ncode\n```");
    }
    #[test]
    fn joined_format_boundaries_keep_the_visible_text() {
        for (a, b) in [
            ("**left**", "**right**"),
            ("*left*", "*right*"),
            ("`left`", "`right`"),
            ("~~left~~", "~~right~~"),
        ] {
            let source = blocks(&[a, b]);
            let (result, _) =
                super::delete_text_selection(&source, point(1, 0, 2), point(2, 0, 2)).unwrap();
            let leaf = super::block_leaves(&result[0].markdown).remove(0);
            assert_eq!(
                super::rich_text::RichText::parse(&leaf.source).text,
                "leght",
                "{a} + {b}"
            );
        }
    }
    #[test]
    fn global_reference_links_use_visible_offsets_when_deleting() {
        let source = blocks(&[
            "keep [链接][target]",
            "[继续][target] tail",
            "[target]: https://example.com",
        ]);
        let (result, _) =
            super::delete_text_selection(&source, point(1, 0, 8), point(2, 0, 3)).unwrap();
        let references = super::md::references(
            &result
                .iter()
                .map(|b| b.markdown.as_str())
                .collect::<Vec<_>>()
                .join("\n\n"),
        );
        let leaf = super::block_leaves(&result[0].markdown).remove(0);
        let text = super::rich_text::RichText::parse(&format!("{}\n\n{references}", leaf.source));
        assert_eq!(text.text, "keep 链续 tail");
    }

    #[gpui::test]
    fn code_block_language_change_updates_markdown_fence(cx: &mut gpui::TestAppContext) {
        let (doc, window) =
            cx.add_window_view(|_, cx| super::DocumentEditor::new(cx, "```go\n{\"ok\":true}\n```"));
        window.simulate_resize(gpui::size(gpui::px(800.), gpui::px(500.)));
        window.run_until_parked();
        let id = doc.read_with(window, |doc, _| doc.blocks[0].id);
        let code = doc.read_with(window, |doc, _| doc.views[&id].source.clone());
        code.update(window, |code, cx| {
            code.set_language("json", cx);
            cx.emit(super::CodeCardEvent::LanguageChanged("json".into()));
        });
        window.run_until_parked();
        doc.read_with(window, |doc, _| {
            assert_eq!(doc.markdown(), "```json\n{\"ok\":true}\n```");
        });
    }

    #[gpui::test]
    fn sync_preview_markdown_keeps_table_quote_and_suffix_views_mounted(
        cx: &mut gpui::TestAppContext,
    ) {
        let initial =
            "# 标题\n\n> 引用一段话\n\n| 列一 | 列二 |\n| --- | --- |\n| A | B |\n\n结尾段落";
        let (doc, window) = cx
            .add_window_view(|_, cx| super::DocumentEditor::new(cx, initial).scrollable_preview());
        window.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
        window.run_until_parked();
        let (quote_id, table_id, tail_id, quote_inline_id, table_entity_id, tail_inline_id) = doc
            .read_with(window, |doc, _| {
                let q = doc.blocks[1].id;
                let t = doc.blocks[2].id;
                let e = doc.blocks[3].id;
                (
                    q,
                    t,
                    e,
                    doc.views[&q].inline[0].entity_id(),
                    doc.views[&t].table.as_ref().unwrap().entity_id(),
                    doc.views[&e].inline[0].entity_id(),
                )
            });

        let edited_cell =
            "# 标题\n\n> 引用两段话\n\n| 列一 | 列二 |\n| --- | --- |\n| A2 | B |\n\n结尾段落";
        doc.update(window, |doc, cx| doc.sync_preview_markdown(edited_cell, cx));
        window.run_until_parked();
        doc.read_with(window, |doc, _| {
            assert_eq!(doc.blocks[1].id, quote_id);
            assert_eq!(doc.blocks[2].id, table_id);
            assert_eq!(doc.blocks[3].id, tail_id);
            assert_eq!(doc.views[&quote_id].inline[0].entity_id(), quote_inline_id);
            assert_eq!(
                doc.views[&table_id].table.as_ref().unwrap().entity_id(),
                table_entity_id
            );
            assert_eq!(doc.views[&tail_id].inline[0].entity_id(), tail_inline_id);
        });

        let inserted = "# 标题\n\n插入新段落\n\n> 引用两段话\n\n| 列一 | 列二 |\n| --- | --- |\n| A2 | B |\n\n结尾段落";
        doc.update(window, |doc, cx| doc.sync_preview_markdown(inserted, cx));
        window.run_until_parked();
        doc.read_with(window, |doc, _| {
            assert_eq!(doc.blocks.len(), 5);
            assert_eq!(doc.blocks[2].id, quote_id);
            assert_eq!(doc.blocks[3].id, table_id);
            assert_eq!(doc.blocks[4].id, tail_id);
            assert_eq!(
                doc.views[&table_id].table.as_ref().unwrap().entity_id(),
                table_entity_id
            );
            assert_eq!(doc.views[&tail_id].inline[0].entity_id(), tail_inline_id);
        });
    }

    #[gpui::test]
    fn sync_preview_markdown_appends_list_items_and_table_rows_incrementally(
        cx: &mut gpui::TestAppContext,
    ) {
        let initial = "- 第一项\n\n| 列一 | 列二 |\n| --- | --- |\n| R1C1 | R1C2 |";
        let (doc, window) = cx
            .add_window_view(|_, cx| super::DocumentEditor::new(cx, initial).scrollable_preview());
        window.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
        window.run_until_parked();
        let (list_id, table_id, first_item_id, table_entity_id, header_cell_id, row1_cell_id) = doc
            .read_with(window, |doc, _| {
                let l = doc.blocks[0].id;
                let t = doc.blocks[1].id;
                (
                    l,
                    t,
                    doc.views[&l].inline[0].entity_id(),
                    doc.views[&t].table.as_ref().unwrap().entity_id(),
                    doc.views[&t].cell_editors[0].entity_id(),
                    doc.views[&t].cell_editors[2].entity_id(),
                )
            });

        let streamed = "- 第一项\n- 第二项\n\n| 列一 | 列二 |\n| --- | --- |\n| R1C1 | R1C2 |\n| R2C1 | R2C2 |";
        doc.update(window, |doc, cx| doc.sync_preview_markdown(streamed, cx));
        window.run_until_parked();
        doc.read_with(window, |doc, cx| {
            assert_eq!(doc.blocks[0].id, list_id);
            assert_eq!(doc.blocks[1].id, table_id);
            assert_eq!(doc.views[&list_id].inline.len(), 2);
            assert_eq!(doc.views[&list_id].inline[0].entity_id(), first_item_id);
            assert_eq!(
                doc.views[&table_id].table.as_ref().unwrap().entity_id(),
                table_entity_id
            );
            assert_eq!(doc.views[&table_id].cell_editors.len(), 6);
            assert_eq!(
                doc.views[&table_id].cell_editors[0].entity_id(),
                header_cell_id
            );
            assert_eq!(
                doc.views[&table_id].cell_editors[2].entity_id(),
                row1_cell_id
            );
            assert_eq!(
                doc.views[&table_id].cell_editors[4].read(cx).content(),
                "R2C1"
            );
            assert_eq!(
                doc.views[&table_id].cell_editors[5].read(cx).content(),
                "R2C2"
            );
        });
    }

    #[test]
    fn table_column_layouts_adapt_to_content_and_visible_link_labels() {
        let mixed = vec![
            vec![
                "勾选".into(),
                "Excel 行".into(),
                "用例".into(),
                "QN 场景".into(),
                "状态".into(),
            ],
            vec![
                "[x]".into(),
                "19".into(),
                "Open V7 上传-机器人允许上传并完成文件管控策略校验".into(),
                "212572".into(),
                "通过".into(),
            ],
        ];
        let layouts = super::table_column_layouts(&mixed);
        assert_eq!(layouts.len(), 5);
        for idx in [0, 1, 3, 4] {
            assert_eq!(layouts[idx].1, 0.0, "column {idx} should stay fixed");
            assert!(
                layouts[idx].0 < 110.0,
                "column {idx} width={}",
                layouts[idx].0
            );
        }
        assert!(layouts[2].1 > 0.0, "long column should be flexible");

        let linked = vec![
            vec!["序号".into(), "链接".into(), "描述".into()],
            vec![
                "1".into(),
                "[详情](https://example.com/very/long/path/that/should/not/widen/this/column)"
                    .into(),
                "这是一段较长的描述内容，需要更多横向展示空间".into(),
            ],
        ];
        let linked_layouts = super::table_column_layouts(&linked);
        assert_eq!(linked_layouts[1].1, 0.0);
        assert!(linked_layouts[1].0 < 110.0);
        assert!(linked_layouts[2].1 > 0.0);

        let equal_short = vec![
            vec!["名称".into(), "说明".into()],
            vec!["甲乙".into(), "丙丁".into()],
        ];
        let equal_layouts = super::table_column_layouts(&equal_short);
        assert_eq!(equal_layouts[0], equal_layouts[1]);
        assert!(equal_layouts[0].1 > 0.0);

        let tiny_and_medium = vec![
            vec!["ID".into(), "标题".into()],
            vec!["1".into(), "应用文件上传下载".into()],
        ];
        let tiny_layouts = super::table_column_layouts(&tiny_and_medium);
        assert_eq!(tiny_layouts[0].1, 0.0);
        assert!(tiny_layouts[1].1 > 0.0);
    }

    #[gpui::test]
    fn markdown_table_preview_sizes_columns_adaptively_and_updates_in_place(
        cx: &mut gpui::TestAppContext,
    ) {
        let initial = "| 勾选 | Excel 行 | 用例 | QN 场景 | 状态 |\n| --- | --- | --- | --- | --- |\n| [x] | 19 | Open V7 上传-机器人允许上传且触发安全管控校验 | 212572 | 通过 |";
        let (doc, window) = cx
            .add_window_view(|_, cx| super::DocumentEditor::new(cx, initial).scrollable_preview());
        window.simulate_resize(gpui::size(gpui::px(820.), gpui::px(600.)));
        window.run_until_parked();

        let table_bounds = window.debug_bounds("data-table").unwrap();
        let c0 = window.debug_bounds("table-header-cell-0").unwrap();
        let c1 = window.debug_bounds("table-header-cell-1").unwrap();
        let c2 = window.debug_bounds("table-header-cell-2").unwrap();
        let c3 = window.debug_bounds("table-header-cell-3").unwrap();
        let c4 = window.debug_bounds("table-header-cell-4").unwrap();
        assert!(c0.size.width < gpui::px(110.), "c0={:?}", c0.size.width);
        assert!(c1.size.width < gpui::px(110.), "c1={:?}", c1.size.width);
        assert!(c3.size.width < gpui::px(110.), "c3={:?}", c3.size.width);
        assert!(c2.size.width > gpui::px(200.), "c2={:?}", c2.size.width);
        assert!(c4.right() <= table_bounds.right());

        let table_entity_id = doc.read_with(window, |doc, _| {
            let block_id = doc.blocks[0].id;
            doc.views[&block_id].table.as_ref().unwrap().entity_id()
        });

        let updated = "| 勾选 | Excel 行 | 用例 | QN 场景 | 状态 |\n| --- | --- | --- | --- | --- |\n| [x] | 19 | Open V7 上传-机器人允许上传且触发安全管控校验 | 212572 | 阻塞原因：等待私网环境权限策略同步完成后再重新验证结果 |";
        doc.update(window, |doc, cx| doc.sync_preview_markdown(updated, cx));
        window.run_until_parked();

        let after_id = doc.read_with(window, |doc, _| {
            let block_id = doc.blocks[0].id;
            doc.views[&block_id].table.as_ref().unwrap().entity_id()
        });
        assert_eq!(after_id, table_entity_id);
        let c4_after = window.debug_bounds("table-header-cell-4").unwrap();
        assert!(
            c4_after.size.width > c4.size.width + gpui::px(40.),
            "before={:?}, after={:?}",
            c4.size.width,
            c4_after.size.width
        );
    }

    #[gpui::test]
    fn floating_toc_expands_on_hover_pins_and_hides_without_headings(
        cx: &mut gpui::TestAppContext,
    ) {
        let markdown = "# Changelog\n\n## Unreleased\n\nBody\n\n## 0.1.3\n\nMore\n";
        let (doc, window) = cx.add_window_view(|_, cx| {
            super::DocumentEditor::new(cx, markdown).toc_style(super::DocumentTocStyle::Floating)
        });
        window.simulate_resize(gpui::size(gpui::px(900.), gpui::px(600.)));
        window.run_until_parked();

        let rail = window
            .debug_bounds("document-floating-toc-rail")
            .expect("floating TOC rail should render when unhovered");
        assert!(
            window
                .debug_bounds("document-floating-toc-popover")
                .is_none()
        );
        assert!(window.debug_bounds("document-expand-toc").is_none());

        window.simulate_mouse_move(rail.center(), None, Default::default());
        window.run_until_parked();
        let pin = window
            .debug_bounds("document-floating-toc-pin")
            .expect("hovering floating TOC rail should open popover with pin button");
        assert!(
            window
                .debug_bounds("document-floating-toc-popover")
                .is_some()
        );
        assert!(
            window
                .debug_bounds("document-floating-toc-docked")
                .is_none()
        );
        assert!(window.debug_bounds("document-floating-toc-rail").is_none());

        // Pin open — transitions to docked left sidebar next to paper.
        window.simulate_click(pin.center(), Default::default());
        window.run_until_parked();
        let docked = window
            .debug_bounds("document-floating-toc-docked")
            .expect("pinning floating TOC should switch to docked sidebar");
        assert!(
            window
                .debug_bounds("document-floating-toc-popover")
                .is_none()
        );
        assert!(window.debug_bounds("document-floating-toc-rail").is_none());
        let paper = window.debug_bounds("document-paper").unwrap();
        assert!(
            paper.left() >= docked.right() - gpui::px(1.),
            "paper ({:?}) must sit to the right of docked TOC ({:?})",
            paper.left(),
            docked.right()
        );

        // Moving pointer away keeps docked sidebar visible.
        window.simulate_mouse_move(
            gpui::point(gpui::px(700.), gpui::px(500.)),
            None,
            Default::default(),
        );
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("document-floating-toc-docked")
                .is_some(),
            "docked floating TOC must stay open when unhovered"
        );

        // Unpin — collapses back to floating rail.
        let pin = window.debug_bounds("document-floating-toc-pin").unwrap();
        window.simulate_click(pin.center(), Default::default());
        window.run_until_parked();
        assert!(
            window
                .debug_bounds("document-floating-toc-docked")
                .is_none()
        );
        assert!(window.debug_bounds("document-floating-toc-rail").is_some());
        assert!(
            window
                .debug_bounds("document-floating-toc-popover")
                .is_none()
        );

        // Document without headings hides all floating TOC elements.
        doc.update(window, |doc, cx| doc.set_markdown("Just a paragraph", cx));
        window.run_until_parked();
        assert!(window.debug_bounds("document-floating-toc").is_none());
        assert!(
            window
                .debug_bounds("document-floating-toc-docked")
                .is_none()
        );
    }

    #[gpui::test]
    fn preview_context_menu_switches_content_width_from_submenu(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        let parsed = super::PreparedFilePreview::parse("# Title\n\nBody paragraph text.");
        let (doc, window) =
            cx.add_window_view(|_, cx| super::DocumentEditor::file_preview(cx, parsed));
        let changed_widths = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let changed_tocs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded_widths = changed_widths.clone();
        let recorded_tocs = changed_tocs.clone();
        let _observer = window.new(|cx: &mut gpui::Context<()>| {
            cx.subscribe(&doc, move |_, _, event: &super::DocumentEvent, _| match event {
                super::DocumentEvent::ContentWidthChanged(width) => {
                    recorded_widths.borrow_mut().push(*width);
                }
                super::DocumentEvent::TocStyleChanged(style) => {
                    recorded_tocs.borrow_mut().push(*style);
                }
                _ => {}
            })
            .detach();
        });
        window.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(800.)));
        window.run_until_parked();

        // Default Classic TOC starts collapsed with the expand button in file preview mode.
        let expand_toc = window
            .debug_bounds("document-expand-toc")
            .expect("classic TOC expand button should render by default in markdown file preview");
        window.simulate_click(expand_toc.center(), gpui::Modifiers::default());
        window.run_until_parked();
        assert!(
            window.debug_bounds("document-collapse-toc").is_some(),
            "classic TOC panel should expand on click"
        );

        let preview_bounds = window
            .debug_bounds("glass-document-scroll-preview")
            .expect("preview should render");
        window.simulate_mouse_down(
            preview_bounds.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();

        let trigger = window
            .debug_bounds("document-context-width-trigger")
            .expect("width trigger should render");
        window.simulate_click(trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let wide_item = window
            .debug_bounds("document-width-wide")
            .expect("wide submenu item should render");
        window.simulate_click(wide_item.center(), gpui::Modifiers::default());
        window.run_until_parked();

        doc.read_with(window, |doc, _| {
            assert_eq!(doc.content_width_mode(), super::DocumentContentWidth::Wide);
        });
        assert_eq!(
            *changed_widths.borrow(),
            vec![super::DocumentContentWidth::Wide]
        );

        // Switch TOC style to Floating via right-click context menu.
        let preview_bounds = window
            .debug_bounds("glass-document-scroll-preview")
            .expect("preview should render");
        window.simulate_mouse_down(
            preview_bounds.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();

        let toc_trigger = window
            .debug_bounds("document-context-toc-trigger")
            .expect("toc style trigger should render");
        window.simulate_click(toc_trigger.center(), gpui::Modifiers::default());
        window.run_until_parked();

        let floating_item = window
            .debug_bounds("document-toc-style-floating")
            .expect("floating toc submenu item should render");
        window.simulate_click(floating_item.center(), gpui::Modifiers::default());
        window.run_until_parked();

        doc.read_with(window, |doc, _| {
            assert_eq!(doc.toc_style_mode(), super::DocumentTocStyle::Floating);
        });
        assert!(
            window.debug_bounds("document-floating-toc-rail").is_some(),
            "floating TOC outline rail should render after switching to Floating"
        );
        assert_eq!(
            *changed_tocs.borrow(),
            vec![super::DocumentTocStyle::Floating]
        );
    }

    #[gpui::test]
    fn floating_toc_rail_keeps_bars_visible_for_many_headings(cx: &mut gpui::TestAppContext) {
        assert_eq!(super::floating_toc_rail_window(10, Some(3), 36), 0..10);
        assert_eq!(super::floating_toc_rail_window(100, Some(0), 36), 0..36);
        assert_eq!(super::floating_toc_rail_window(100, Some(50), 36), 32..68);
        assert_eq!(super::floating_toc_rail_window(100, Some(95), 36), 64..100);

        let mut source = String::from("---\nkind: spec\nstatus: draft\n---\n\n");
        for i in 1..=80 {
            source.push_str(&format!("## Section {i}\n\nParagraph {i}.\n\n"));
        }
        let parsed = super::PreparedFilePreview::parse(&source);
        assert!(
            parsed
                .rendered
                .iter()
                .all(|block| !block.label.contains('\n') && !block.label.contains('\r')),
            "TOC labels must be normalized to a single line"
        );

        let (doc, window) = cx.add_window_view(|_, cx| {
            super::DocumentEditor::file_preview(cx, parsed)
                .toc_style(super::DocumentTocStyle::Floating)
        });
        window.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(800.)));
        window.run_until_parked();

        let rail = window
            .debug_bounds("document-floating-toc-rail")
            .expect("floating TOC rail should render");
        let bar = window
            .debug_bounds("document-floating-toc-rail-bar")
            .expect("floating TOC rail bar should render");
        assert!(
            bar.size.height >= gpui::px(2.),
            "rail bar must not shrink to 0px when there are many headings: rail={rail:?} bar={bar:?}"
        );
        assert!(
            rail.size.height <= gpui::px(360.5),
            "rail should fit cleanly inside max height: rail={rail:?}"
        );
        drop(doc);
    }
}
