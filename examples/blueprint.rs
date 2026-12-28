//! Offline Unreal-style Blueprint node-graph demo: cargo run --example blueprint
use gpui::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_glint::{
    components::{
        BlueprintData, BlueprintEdge, BlueprintEvent, BlueprintGraph, BlueprintNode,
        BlueprintNodeTemplate, BlueprintPin, GlintAssets, Icon, NodeExecutionState, NodeTone,
        PinDirection, PinKind,
    },
    theme::ThemePreset,
};

fn demo_templates() -> Vec<BlueprintNodeTemplate> {
    vec![
        BlueprintNodeTemplate::new("agent", "Agent 节点", "AI")
            .description("执行模型推理与工具调用")
            .icon(Icon::Sparkles)
            .tone(NodeTone::Blue),
        BlueprintNodeTemplate::new("approval", "人工审批闸门", "流程")
            .description("暂停等待确认或批注")
            .icon(Icon::Shield)
            .tone(NodeTone::Amber),
        BlueprintNodeTemplate::new("command", "Shell 命令", "系统")
            .description("执行构建/测试命令")
            .icon(Icon::Shell)
            .tone(NodeTone::Teal),
        BlueprintNodeTemplate::new("script", "JS 编排脚本", "逻辑")
            .description("数据转换与分支编排")
            .icon(Icon::Code)
            .tone(NodeTone::Green),
    ]
}

fn demo_data() -> BlueprintData {
    BlueprintData {
        nodes: vec![
            BlueprintNode::new("start", "On Workflow Start")
                .subtitle("Event")
                .summary("接收用户任务输入并启动执行流")
                .icon(Icon::Play)
                .tone(NodeTone::Event)
                .position(60.0, 156.0)
                .removable(false)
                .execution(NodeExecutionState::Completed)
                .outputs([
                    BlueprintPin::exec_out("exec_out"),
                    BlueprintPin::new("input", "input", PinKind::String, PinDirection::Output),
                ]),
            BlueprintNode::new("triage", "问题排查与方案")
                .subtitle("Agent")
                .summary("只读分析 {{input}} 并输出修改方案")
                .icon(Icon::Sparkles)
                .tone(NodeTone::Blue)
                .position(372.0, 132.0)
                .execution(NodeExecutionState::Completed)
                .inputs([
                    BlueprintPin::exec_in("exec_in"),
                    BlueprintPin::new("data_in", "input", PinKind::String, PinDirection::Input),
                ])
                .outputs([
                    BlueprintPin::exec_out("exec_out"),
                    BlueprintPin::new("data_out", "output", PinKind::String, PinDirection::Output),
                ]),
            BlueprintNode::new("approve", "人工审批方案")
                .subtitle("Approval")
                .summary("确认修改范围与风险")
                .icon(Icon::Shield)
                .tone(NodeTone::Amber)
                .position(684.0, 132.0)
                .execution(NodeExecutionState::Waiting)
                .inputs([
                    BlueprintPin::exec_in("exec_in"),
                    BlueprintPin::new("data_in", "review", PinKind::String, PinDirection::Input),
                ])
                .outputs([
                    BlueprintPin::exec_out("exec_out"),
                    BlueprintPin::new(
                        "comment",
                        "comment",
                        PinKind::String,
                        PinDirection::Output,
                    ),
                ]),
            BlueprintNode::new("verify", "运行检查与测试")
                .subtitle("Command")
                .summary("cargo test -p glint-workbench")
                .icon(Icon::Shell)
                .tone(NodeTone::Teal)
                .position(996.0, 156.0)
                .execution(NodeExecutionState::Pending)
                .inputs([
                    BlueprintPin::exec_in("exec_in"),
                    BlueprintPin::new("data_in", "note", PinKind::String, PinDirection::Input),
                ])
                .outputs([BlueprintPin::exec_out("exec_out")]),
        ],
        edges: vec![
            BlueprintEdge::new("start", "exec_out", "triage", "exec_in").active(true),
            BlueprintEdge::new("start", "input", "triage", "data_in"),
            BlueprintEdge::new("triage", "exec_out", "approve", "exec_in").active(true),
            BlueprintEdge::new("triage", "data_out", "approve", "data_in"),
            BlueprintEdge::new("approve", "exec_out", "verify", "exec_in"),
            BlueprintEdge::new("approve", "comment", "verify", "data_in"),
        ],
    }
}

fn main() {
    gpui_platform::application()
        .with_assets(GlintAssets)
        .run(|cx: &mut App| {
            let mut counter = 1usize;
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1280.), px(780.)),
                        cx,
                    ))),
                    ..Default::default()
                },
                |_, cx| {
                    let graph = cx.new(|cx| {
                        let mut g = BlueprintGraph::new(cx);
                        g.set_theme(ThemePreset::DarkMidnight, cx);
                        g.set_templates(demo_templates(), cx);
                        g.set_data(demo_data(), cx);
                        g.fit_to_view(cx);
                        g
                    });
                    cx.subscribe(&graph, move |graph, event: &BlueprintEvent, cx| {
                        if let BlueprintEvent::AddNodeRequested {
                            template_kind,
                            position,
                        } = event
                        {
                            counter += 1;
                            let (title, tone, icon) = match template_kind.as_str() {
                                "approval" => ("人工审批", NodeTone::Amber, Icon::Shield),
                                "command" => ("Shell 命令", NodeTone::Teal, Icon::Shell),
                                "script" => ("JS 脚本", NodeTone::Green, Icon::Code),
                                _ => ("Agent 节点", NodeTone::Blue, Icon::Sparkles),
                            };
                            let node = BlueprintNode::new(
                                format!("{template_kind}_{counter}"),
                                format!("{title} {counter}"),
                            )
                            .subtitle(template_kind.clone())
                            .icon(icon)
                            .tone(tone)
                            .position(position.0, position.1)
                            .inputs([
                                BlueprintPin::exec_in("exec_in"),
                                BlueprintPin::new(
                                    "data_in",
                                    "data",
                                    PinKind::String,
                                    PinDirection::Input,
                                ),
                            ])
                            .outputs([
                                BlueprintPin::exec_out("exec_out"),
                                BlueprintPin::new(
                                    "data_out",
                                    "output",
                                    PinKind::String,
                                    PinDirection::Output,
                                ),
                            ]);
                            graph.update(cx, |g, cx| {
                                let mut data = g.data().clone();
                                data.nodes.push(node);
                                g.set_data(data, cx);
                            });
                        }
                    })
                    .detach();
                    graph
                },
            )
            .unwrap();
            cx.activate(true);
        });
}
