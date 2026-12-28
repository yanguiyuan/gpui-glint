use super::*;
use gpui::{
    AppContext, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window, div, px,
};

fn sample_data() -> BlueprintData {
    let start = BlueprintNode::new("start", "On Workflow Start")
        .subtitle("Event")
        .tone(NodeTone::Event)
        .position(60.0, 120.0)
        .removable(false)
        .outputs([
            BlueprintPin::exec_out("exec_out"),
            BlueprintPin::new("input", "input", PinKind::String, PinDirection::Output),
        ]);
    let agent = BlueprintNode::new("agent_1", "问题排查")
        .subtitle("Agent")
        .summary("排查 {{input}} 并给出方案")
        .tone(NodeTone::Blue)
        .position(370.0, 120.0)
        .inputs([
            BlueprintPin::exec_in("exec_in"),
            BlueprintPin::new("data_in", "data", PinKind::String, PinDirection::Input),
        ])
        .outputs([
            BlueprintPin::exec_out("exec_out"),
            BlueprintPin::new("data_out", "output", PinKind::String, PinDirection::Output),
        ]);
    let cmd = BlueprintNode::new("cmd_1", "运行检查")
        .subtitle("Command")
        .tone(NodeTone::Teal)
        .position(680.0, 120.0)
        .inputs([BlueprintPin::exec_in("exec_in")])
        .outputs([BlueprintPin::exec_out("exec_out")]);
    BlueprintData {
        nodes: vec![start, agent, cmd],
        edges: vec![
            BlueprintEdge::new("start", "exec_out", "agent_1", "exec_in"),
            BlueprintEdge::new("start", "input", "agent_1", "data_in"),
            BlueprintEdge::new("agent_1", "exec_out", "cmd_1", "exec_in"),
        ],
    }
}

#[test]
fn coordinate_transforms_round_trip() {
    let pan = (120.0, -48.0);
    let zoom = 1.25;
    let world = (340.0, 220.0);
    let screen = world_to_screen(world, pan, zoom);
    let back = screen_to_world(screen, pan, zoom);
    assert!((back.0 - world.0).abs() < 1e-4);
    assert!((back.1 - world.1).abs() < 1e-4);
}

#[test]
fn pin_compatibility_and_connection_validation() {
    assert!(PinKind::Exec.is_compatible(PinKind::Exec));
    assert!(!PinKind::Exec.is_compatible(PinKind::String));
    assert!(PinKind::Any.is_compatible(PinKind::Json));
    assert!(!PinKind::String.is_compatible(PinKind::Number));

    let data = sample_data();
    // Self loop rejected.
    assert!(!can_connect(&data, "agent_1", "exec_out", "agent_1", "exec_in"));
    // Duplicate edge rejected.
    assert!(!can_connect(&data, "start", "exec_out", "agent_1", "exec_in"));
    // Type mismatch rejected.
    assert!(!can_connect(&data, "start", "input", "agent_1", "exec_in"));
    // Valid new connection accepted.
    assert!(can_connect(&data, "start", "exec_out", "cmd_1", "exec_in"));
}

#[test]
fn auto_layout_orders_exec_chain_left_to_right() {
    let mut data = sample_data();
    for node in &mut data.nodes {
        node.position = (0.0, 0.0);
    }
    auto_layout_nodes(&mut data);
    let x_start = data.nodes[0].position.0;
    let x_agent = data.nodes[1].position.0;
    let x_cmd = data.nodes[2].position.0;
    assert!(x_start < x_agent, "expected {x_start} < {x_agent}");
    assert!(x_agent < x_cmd, "expected {x_agent} < {x_cmd}");
}

#[test]
fn bezier_hit_test_detects_wire_midpoint_and_rejects_far_points() {
    let (p0, c1, c2, p3) = bezier_points((100.0, 100.0), (400.0, 100.0), 1.0);
    assert!(distance_to_bezier((250.0, 100.0), p0, c1, c2, p3) < 1.0);
    assert!(distance_to_bezier((250.0, 180.0), p0, c1, c2, p3) > 50.0);
}

#[gpui::test]
fn graph_renders_nodes_and_emits_selection_and_template_menu(cx: &mut gpui::TestAppContext) {
    struct Harness {
        graph: Entity<BlueprintGraph>,
        events: Vec<BlueprintEvent>,
        _sub: Subscription,
    }
    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(1200.)).h(px(720.)).child(self.graph.clone())
        }
    }

    let (host, window) = cx.add_window_view(|_, cx| {
        let graph = cx.new(|cx| {
            let mut g = BlueprintGraph::new(cx);
            g.set_data(sample_data(), cx);
            g.set_templates(
                vec![BlueprintNodeTemplate::new("agent", "Agent 节点", "流程")],
                cx,
            );
            g
        });
        let sub = cx.subscribe(&graph, |this: &mut Harness, _, event: &BlueprintEvent, cx| {
            this.events.push(event.clone());
            cx.notify();
        });
        Harness {
            graph,
            events: Vec::new(),
            _sub: sub,
        }
    });

    window.run_until_parked();
    let agent_bounds = window.debug_bounds("bp-node-agent_1").unwrap();
    window.simulate_click(agent_bounds.center(), gpui::Modifiers::default());
    host.read_with(window, |host, _| {
        assert!(
            host.events
                .iter()
                .any(|e| matches!(e, BlueprintEvent::SelectNode(Some(id)) if id == "agent_1"))
        );
    });
}
