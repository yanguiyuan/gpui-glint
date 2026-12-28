//! Unreal Engine-inspired interactive node-graph ("Blueprint") component.
//!
//! Host applications supply [`BlueprintData`] and optional [`BlueprintNodeTemplate`]
//! definitions, then subscribe to [`BlueprintEvent`] to apply mutations such as
//! moving nodes, wiring execution/data pins, creating/removing nodes, or running
//! topological auto-layout. The component itself carries no domain-specific state.

use super::Icon;
use crate::theme::ThemePreset;
use gpui::{Bounds, Context, EventEmitter, FocusHandle, Focusable, Pixels, Point, point, px};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

mod canvas;
mod render;
#[cfg(test)]
mod tests;

pub const DEFAULT_NODE_WIDTH: f32 = 240.0;
pub const NODE_HEADER_HEIGHT: f32 = 32.0;
pub const NODE_PIN_ROW_HEIGHT: f32 = 24.0;
pub const NODE_PIN_PAD_Y: f32 = 8.0;
pub const NODE_SUMMARY_HEIGHT: f32 = 36.0;
pub const SNAP_GRID_SIZE: f32 = 12.0;
pub const MIN_ZOOM: f32 = 0.45;
pub const MAX_ZOOM: f32 = 1.80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PinDirection {
    Input,
    Output,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PinKind {
    /// Execution flow pin (classic UE pentagon arrow). Only connects to `Exec`.
    #[default]
    Exec,
    /// String / text template pin (magenta).
    String,
    /// Boolean pin (crimson).
    Bool,
    /// Numeric pin (emerald).
    Number,
    /// Structured JSON / object pin (sky blue).
    Json,
    /// Wildcard data pin compatible with any non-`Exec` pin (amber).
    Any,
}

impl PinKind {
    pub fn color(self, dark: bool) -> u32 {
        match self {
            Self::Exec => {
                if dark {
                    0xf1f5f9
                } else {
                    0x1e293b
                }
            }
            Self::String => 0xec4899,
            Self::Bool => 0xef4444,
            Self::Number => 0x22c55e,
            Self::Json => 0x38bdf8,
            Self::Any => 0xf59e0b,
        }
    }

    pub fn is_compatible(self, other: Self) -> bool {
        match (self, other) {
            (Self::Exec, Self::Exec) => true,
            (Self::Exec, _) | (_, Self::Exec) => false,
            (Self::Any, _) | (_, Self::Any) => true,
            (a, b) => a == b,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeTone {
    Event,
    #[default]
    Blue,
    Amber,
    Teal,
    Green,
    Purple,
    Neutral,
    Custom(u32),
}

impl NodeTone {
    pub fn header_color(self) -> u32 {
        match self {
            Self::Event => 0xc93b3b,
            Self::Blue => 0x2563eb,
            Self::Amber => 0xd97706,
            Self::Teal => 0x0d9488,
            Self::Green => 0x16a34a,
            Self::Purple => 0x7c3aed,
            Self::Neutral => 0x475569,
            Self::Custom(hex) => hex,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeExecutionState {
    #[default]
    Idle,
    Pending,
    Running,
    Waiting,
    Completed,
    Failed,
}

impl NodeExecutionState {
    pub fn badge(self) -> Option<(&'static str, u32)> {
        match self {
            Self::Idle => None,
            Self::Pending => Some(("待执行", 0x94a3b8)),
            Self::Running => Some(("执行中", 0x38bdf8)),
            Self::Waiting => Some(("待审批", 0xf59e0b)),
            Self::Completed => Some(("已完成", 0x22c55e)),
            Self::Failed => Some(("失败", 0xef4444)),
        }
    }

    pub fn glow_color(self) -> Option<u32> {
        match self {
            Self::Idle | Self::Pending => None,
            Self::Running => Some(0x38bdf8),
            Self::Waiting => Some(0xf59e0b),
            Self::Completed => Some(0x22c55e),
            Self::Failed => Some(0xef4444),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlueprintPin {
    pub id: String,
    pub label: String,
    pub kind: PinKind,
    pub direction: PinDirection,
    /// Whether this pin accepts multiple simultaneous connections.
    pub multi: bool,
}

impl BlueprintPin {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        kind: PinKind,
        direction: PinDirection,
    ) -> Self {
        let multi = matches!(
            (kind, direction),
            (PinKind::Exec, PinDirection::Input) | (_, PinDirection::Output)
        ) && !matches!((kind, direction), (PinKind::Exec, PinDirection::Output));
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            direction,
            multi,
        }
    }

    pub fn exec_in(id: impl Into<String>) -> Self {
        Self::new(id, "", PinKind::Exec, PinDirection::Input)
    }

    pub fn exec_out(id: impl Into<String>) -> Self {
        Self::new(id, "", PinKind::Exec, PinDirection::Output)
    }

    pub fn multi(mut self, multi: bool) -> Self {
        self.multi = multi;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlueprintNode {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub summary: String,
    pub icon: Option<Icon>,
    pub tone: NodeTone,
    pub position: (f32, f32),
    pub width: f32,
    pub removable: bool,
    pub execution: NodeExecutionState,
    pub inputs: Vec<BlueprintPin>,
    pub outputs: Vec<BlueprintPin>,
}

impl BlueprintNode {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: String::new(),
            summary: String::new(),
            icon: None,
            tone: NodeTone::default(),
            position: (0.0, 0.0),
            width: DEFAULT_NODE_WIDTH,
            removable: true,
            execution: NodeExecutionState::Idle,
            inputs: Vec::new(),
            outputs: Vec::new(),
        }
    }

    pub fn subtitle(mut self, value: impl Into<String>) -> Self {
        self.subtitle = value.into();
        self
    }

    pub fn summary(mut self, value: impl Into<String>) -> Self {
        self.summary = value.into();
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tone(mut self, tone: NodeTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn position(mut self, x: f32, y: f32) -> Self {
        self.position = (x, y);
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(160.0);
        self
    }

    pub fn removable(mut self, removable: bool) -> Self {
        self.removable = removable;
        self
    }

    pub fn execution(mut self, state: NodeExecutionState) -> Self {
        self.execution = state;
        self
    }

    pub fn inputs(mut self, pins: impl IntoIterator<Item = BlueprintPin>) -> Self {
        self.inputs = pins.into_iter().collect();
        self
    }

    pub fn outputs(mut self, pins: impl IntoIterator<Item = BlueprintPin>) -> Self {
        self.outputs = pins.into_iter().collect();
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlueprintEdge {
    pub id: String,
    pub from_node: String,
    pub from_pin: String,
    pub to_node: String,
    pub to_pin: String,
    pub active: bool,
}

impl BlueprintEdge {
    pub fn new(
        from_node: impl Into<String>,
        from_pin: impl Into<String>,
        to_node: impl Into<String>,
        to_pin: impl Into<String>,
    ) -> Self {
        let from_node = from_node.into();
        let from_pin = from_pin.into();
        let to_node = to_node.into();
        let to_pin = to_pin.into();
        let id = format!("{from_node}:{from_pin}->{to_node}:{to_pin}");
        Self {
            id,
            from_node,
            from_pin,
            to_node,
            to_pin,
            active: false,
        }
    }

    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlueprintNodeTemplate {
    pub kind: String,
    pub title: String,
    pub category: String,
    pub description: String,
    pub icon: Option<Icon>,
    pub tone: NodeTone,
}

impl BlueprintNodeTemplate {
    pub fn new(
        kind: impl Into<String>,
        title: impl Into<String>,
        category: impl Into<String>,
    ) -> Self {
        Self {
            kind: kind.into(),
            title: title.into(),
            category: category.into(),
            description: String::new(),
            icon: None,
            tone: NodeTone::default(),
        }
    }

    pub fn description(mut self, value: impl Into<String>) -> Self {
        self.description = value.into();
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tone(mut self, tone: NodeTone) -> Self {
        self.tone = tone;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlueprintData {
    pub nodes: Vec<BlueprintNode>,
    pub edges: Vec<BlueprintEdge>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlueprintEvent {
    SelectNode(Option<String>),
    NodeMoved {
        node_id: String,
        position: (f32, f32),
    },
    EdgeCreated(BlueprintEdge),
    EdgeRemoved(String),
    NodeRemoved(String),
    AddNodeRequested {
        template_kind: String,
        position: (f32, f32),
    },
    AutoLayoutRequested,
}

pub(crate) fn node_height(node: &BlueprintNode) -> f32 {
    let rows = node.inputs.len().max(node.outputs.len()).max(1) as f32;
    let summary = if node.summary.trim().is_empty() {
        0.0
    } else {
        NODE_SUMMARY_HEIGHT
    };
    NODE_HEADER_HEIGHT + NODE_PIN_PAD_Y * 2.0 + rows * NODE_PIN_ROW_HEIGHT + summary
}

pub(crate) fn pin_world_position(
    node: &BlueprintNode,
    pin_id: &str,
    direction: PinDirection,
) -> Option<(f32, f32)> {
    let list = match direction {
        PinDirection::Input => &node.inputs,
        PinDirection::Output => &node.outputs,
    };
    let idx = list.iter().position(|pin| pin.id == pin_id)?;
    let x = match direction {
        PinDirection::Input => node.position.0 + 16.0,
        PinDirection::Output => node.position.0 + node.width - 16.0,
    };
    let y = node.position.1
        + NODE_HEADER_HEIGHT
        + NODE_PIN_PAD_Y
        + (idx as f32 + 0.5) * NODE_PIN_ROW_HEIGHT;
    Some((x, y))
}

pub(crate) fn world_to_screen(pt: (f32, f32), pan: (f32, f32), zoom: f32) -> (f32, f32) {
    (pt.0 * zoom + pan.0, pt.1 * zoom + pan.1)
}

pub(crate) fn screen_to_world(pt: (f32, f32), pan: (f32, f32), zoom: f32) -> (f32, f32) {
    let z = zoom.max(0.01);
    ((pt.0 - pan.0) / z, (pt.1 - pan.1) / z)
}

pub(crate) fn snap_to_grid(pt: (f32, f32)) -> (f32, f32) {
    (
        (pt.0 / SNAP_GRID_SIZE).round() * SNAP_GRID_SIZE,
        (pt.1 / SNAP_GRID_SIZE).round() * SNAP_GRID_SIZE,
    )
}

/// Computes cubic Bézier curve points `(p0, c1, c2, p3)` in local canvas pixels.
/// Note: GPUI's `PathBuilder::cubic_bezier_to` takes `(to, control_a, control_b)`.
pub(crate) fn bezier_points(
    from: (f32, f32),
    to: (f32, f32),
    zoom: f32,
) -> (Point<Pixels>, Point<Pixels>, Point<Pixels>, Point<Pixels>) {
    let dx = to.0 - from.0;
    let handle = if dx >= 0.0 {
        (dx * 0.5).clamp(40.0 * zoom, 220.0 * zoom)
    } else {
        ((-dx) * 0.45 + 60.0 * zoom).clamp(70.0 * zoom, 260.0 * zoom)
    };
    (
        point(px(from.0), px(from.1)),
        point(px(from.0 + handle), px(from.1)),
        point(px(to.0 - handle), px(to.1)),
        point(px(to.0), px(to.1)),
    )
}

pub(crate) fn distance_to_bezier(
    cursor: (f32, f32),
    p0: Point<Pixels>,
    c1: Point<Pixels>,
    c2: Point<Pixels>,
    p3: Point<Pixels>,
) -> f32 {
    let (x0, y0) = (f32::from(p0.x), f32::from(p0.y));
    let (x1, y1) = (f32::from(c1.x), f32::from(c1.y));
    let (x2, y2) = (f32::from(c2.x), f32::from(c2.y));
    let (x3, y3) = (f32::from(p3.x), f32::from(p3.y));
    let mut best = f32::INFINITY;
    let steps = 28usize;
    let mut prev = (x0, y0);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let bx = u * u * u * x0 + 3.0 * u * u * t * x1 + 3.0 * u * t * t * x2 + t * t * t * x3;
        let by = u * u * u * y0 + 3.0 * u * u * t * y1 + 3.0 * u * t * t * y2 + t * t * t * y3;
        let d = distance_to_segment(cursor, prev, (bx, by));
        if d < best {
            best = d;
        }
        prev = (bx, by);
    }
    best
}

fn distance_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= f32::EPSILON {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = a.0 + t * dx;
    let proj_y = a.1 + t * dy;
    ((p.0 - proj_x).powi(2) + (p.1 - proj_y).powi(2)).sqrt()
}

pub(crate) fn find_pin<'a>(
    data: &'a BlueprintData,
    node_id: &str,
    pin_id: &str,
    direction: PinDirection,
) -> Option<&'a BlueprintPin> {
    let node = data.nodes.iter().find(|n| n.id == node_id)?;
    let list = match direction {
        PinDirection::Input => &node.inputs,
        PinDirection::Output => &node.outputs,
    };
    list.iter().find(|p| p.id == pin_id)
}

pub fn can_connect(
    data: &BlueprintData,
    from_node: &str,
    from_pin: &str,
    to_node: &str,
    to_pin: &str,
) -> bool {
    if from_node == to_node {
        return false;
    }
    let Some(out_pin) = find_pin(data, from_node, from_pin, PinDirection::Output) else {
        return false;
    };
    let Some(in_pin) = find_pin(data, to_node, to_pin, PinDirection::Input) else {
        return false;
    };
    if !out_pin.kind.is_compatible(in_pin.kind) {
        return false;
    }
    !data.edges.iter().any(|e| {
        e.from_node == from_node
            && e.from_pin == from_pin
            && e.to_node == to_node
            && e.to_pin == to_pin
    })
}

pub(crate) fn pin_is_connected(
    data: &BlueprintData,
    node_id: &str,
    pin_id: &str,
    direction: PinDirection,
) -> bool {
    match direction {
        PinDirection::Input => data
            .edges
            .iter()
            .any(|e| e.to_node == node_id && e.to_pin == pin_id),
        PinDirection::Output => data
            .edges
            .iter()
            .any(|e| e.from_node == node_id && e.from_pin == pin_id),
    }
}

/// Arranges nodes left-to-right into topological layers, prioritizing `Exec` edges.
pub fn auto_layout_nodes(data: &mut BlueprintData) {
    if data.nodes.is_empty() {
        return;
    }
    let node_ids: Vec<String> = data.nodes.iter().map(|n| n.id.clone()).collect();
    let id_to_idx: HashMap<&str, usize> = node_ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    let count = data.nodes.len();

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut indegree: Vec<usize> = vec![0; count];

    let has_exec_edges = data.edges.iter().any(|e| {
        find_pin(data, &e.from_node, &e.from_pin, PinDirection::Output)
            .is_some_and(|p| p.kind == PinKind::Exec)
    });

    let mut seen_pairs: HashSet<(usize, usize)> = HashSet::new();
    for edge in &data.edges {
        if has_exec_edges
            && !find_pin(data, &edge.from_node, &edge.from_pin, PinDirection::Output)
                .is_some_and(|p| p.kind == PinKind::Exec)
        {
            continue;
        }
        if let (Some(&u), Some(&v)) = (
            id_to_idx.get(edge.from_node.as_str()),
            id_to_idx.get(edge.to_node.as_str()),
        ) && u != v
            && seen_pairs.insert((u, v))
        {
            adj[u].push(v);
            indegree[v] += 1;
        }
    }

    let mut layer = vec![0usize; count];
    let mut queue = VecDeque::new();
    for (i, &deg) in indegree.iter().enumerate() {
        if deg == 0 {
            queue.push_back(i);
        }
    }
    let mut visited = 0usize;
    while let Some(u) = queue.pop_front() {
        visited += 1;
        for &v in &adj[u] {
            layer[v] = layer[v].max(layer[u] + 1);
            indegree[v] = indegree[v].saturating_sub(1);
            if indegree[v] == 0 {
                queue.push_back(v);
            }
        }
    }
    if visited < count {
        for (i, l) in layer.iter_mut().enumerate() {
            if indegree[i] > 0 {
                *l = (*l).max(i);
            }
        }
    }

    let mut columns: HashMap<usize, Vec<usize>> = HashMap::new();
    for (idx, &col) in layer.iter().enumerate() {
        columns.entry(col).or_default().push(idx);
    }
    let mut col_keys: Vec<usize> = columns.keys().copied().collect();
    col_keys.sort();

    let col_step = 310.0;
    let row_step = 180.0;
    let start_x = 60.0;
    let base_y = 120.0;

    for col in col_keys {
        if let Some(members) = columns.get(&col) {
            let total_h = (members.len().saturating_sub(1)) as f32 * row_step;
            for (row, &node_idx) in members.iter().enumerate() {
                let x = start_x + col as f32 * col_step;
                let y = (base_y + row as f32 * row_step - total_h * 0.25).max(48.0);
                data.nodes[node_idx].position = snap_to_grid((x, y));
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum DragMode {
    PanCanvas {
        start_cursor: (f32, f32),
        start_pan: (f32, f32),
        button: gpui::MouseButton,
        moved: bool,
    },
    MoveNode {
        node_id: String,
        start_cursor_world: (f32, f32),
        start_node_pos: (f32, f32),
        moved: bool,
    },
    ConnectWire {
        anchor_node: String,
        anchor_pin: String,
        anchor_dir: PinDirection,
        kind: PinKind,
        anchor_world: (f32, f32),
        cursor_local: (f32, f32),
        snap_target: Option<(String, String, PinDirection, (f32, f32))>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct ContextMenuState {
    pub(crate) local_pos: (f32, f32),
    pub(crate) world_pos: (f32, f32),
}

pub struct BlueprintGraph {
    pub(crate) data: BlueprintData,
    pub(crate) templates: Vec<BlueprintNodeTemplate>,
    pub(crate) theme: Option<ThemePreset>,
    pub(crate) read_only: bool,
    pub(crate) pan: (f32, f32),
    pub(crate) zoom: f32,
    pub(crate) selected_node: Option<String>,
    pub(crate) selected_edge: Option<String>,
    pub(crate) hovered_edge: Option<String>,
    pub(crate) drag_mode: Option<DragMode>,
    pub(crate) context_menu: Option<ContextMenuState>,
    pub(crate) viewport_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(crate) focus: FocusHandle,
    needs_fit: bool,
}

impl EventEmitter<BlueprintEvent> for BlueprintGraph {}

impl Focusable for BlueprintGraph {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BlueprintGraph {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            data: BlueprintData::default(),
            templates: Vec::new(),
            theme: None,
            read_only: false,
            pan: (40.0, 40.0),
            zoom: 1.0,
            selected_node: None,
            selected_edge: None,
            hovered_edge: None,
            drag_mode: None,
            context_menu: None,
            viewport_bounds: Rc::new(Cell::new(Bounds::default())),
            focus: cx.focus_handle(),
            needs_fit: false,
        }
    }

    pub fn data(&self) -> &BlueprintData {
        &self.data
    }

    pub fn set_data(&mut self, data: BlueprintData, cx: &mut Context<Self>) {
        if self
            .selected_node
            .as_deref()
            .is_some_and(|id| !data.nodes.iter().any(|n| n.id == id))
        {
            self.selected_node = None;
        }
        if self
            .selected_edge
            .as_deref()
            .is_some_and(|id| !data.edges.iter().any(|e| e.id == id))
        {
            self.selected_edge = None;
        }
        self.data = data;
        cx.notify();
    }

    pub fn set_templates(
        &mut self,
        templates: Vec<BlueprintNodeTemplate>,
        cx: &mut Context<Self>,
    ) {
        self.templates = templates;
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            cx.notify();
        }
    }

    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if self.read_only != read_only {
            self.read_only = read_only;
            if read_only {
                self.context_menu = None;
            }
            cx.notify();
        }
    }

    pub fn selected_node(&self) -> Option<&str> {
        self.selected_node.as_deref()
    }

    pub fn set_selected_node(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.selected_node != id {
            self.selected_node = id;
            cx.notify();
        }
    }

    pub fn auto_layout(&mut self, cx: &mut Context<Self>) {
        auto_layout_nodes(&mut self.data);
        self.fit_to_view(cx);
        cx.emit(BlueprintEvent::AutoLayoutRequested);
        cx.notify();
    }

    pub fn fit_to_view(&mut self, cx: &mut Context<Self>) {
        let bounds = self.viewport_bounds.get();
        let vw = f32::from(bounds.size.width);
        let vh = f32::from(bounds.size.height);
        if vw <= 10.0 || vh <= 10.0 {
            self.needs_fit = true;
            cx.notify();
            return;
        }
        self.apply_fit(vw, vh);
        cx.notify();
    }

    pub(crate) fn maybe_apply_deferred_fit(&mut self, vw: f32, vh: f32) {
        if self.needs_fit && vw > 10.0 && vh > 10.0 {
            self.needs_fit = false;
            self.apply_fit(vw, vh);
        }
    }

    fn apply_fit(&mut self, vw: f32, vh: f32) {
        if self.data.nodes.is_empty() {
            self.pan = (40.0, 40.0);
            self.zoom = 1.0;
            return;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for node in &self.data.nodes {
            let h = node_height(node);
            min_x = min_x.min(node.position.0);
            min_y = min_y.min(node.position.1);
            max_x = max_x.max(node.position.0 + node.width);
            max_y = max_y.max(node.position.1 + h);
        }
        let pad = 64.0;
        let content_w = (max_x - min_x).max(120.0);
        let content_h = (max_y - min_y).max(100.0);
        let zoom_x = (vw - pad * 2.0) / content_w;
        let zoom_y = (vh - pad * 2.0) / content_h;
        let zoom = zoom_x.min(zoom_y).clamp(MIN_ZOOM, 1.15);
        self.zoom = zoom;
        let cx_world = (min_x + max_x) * 0.5;
        let cy_world = (min_y + max_y) * 0.5;
        self.pan = (vw * 0.5 - cx_world * zoom, vh * 0.5 - cy_world * zoom);
    }

    pub(crate) fn window_to_local(&self, pos: Point<Pixels>) -> (f32, f32) {
        let origin = self.viewport_bounds.get().origin;
        (f32::from(pos.x - origin.x), f32::from(pos.y - origin.y))
    }

    pub(crate) fn set_zoom_at(&mut self, next_zoom: f32, local_anchor: (f32, f32)) {
        let next_zoom = next_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let world_anchor = screen_to_world(local_anchor, self.pan, self.zoom);
        self.zoom = next_zoom;
        self.pan = (
            local_anchor.0 - world_anchor.0 * next_zoom,
            local_anchor.1 - world_anchor.1 * next_zoom,
        );
    }

    pub(crate) fn find_edge_at(&self, local_cursor: (f32, f32)) -> Option<String> {
        let threshold = 9.0;
        let mut best: Option<(f32, String)> = None;
        for edge in &self.data.edges {
            let Some(from_node) = self.data.nodes.iter().find(|n| n.id == edge.from_node) else {
                continue;
            };
            let Some(to_node) = self.data.nodes.iter().find(|n| n.id == edge.to_node) else {
                continue;
            };
            let (Some(fw), Some(tw)) = (
                pin_world_position(from_node, &edge.from_pin, PinDirection::Output),
                pin_world_position(to_node, &edge.to_pin, PinDirection::Input),
            ) else {
                continue;
            };
            let fs = world_to_screen(fw, self.pan, self.zoom);
            let ts = world_to_screen(tw, self.pan, self.zoom);
            let (p0, c1, c2, p3) = bezier_points(fs, ts, self.zoom);
            let dist = distance_to_bezier(local_cursor, p0, c1, c2, p3);
            if dist <= threshold && best.as_ref().is_none_or(|(d, _)| dist < *d) {
                best = Some((dist, edge.id.clone()));
            }
        }
        best.map(|(_, id)| id)
    }

    pub(crate) fn find_snap_pin(
        &self,
        local_cursor: (f32, f32),
        anchor_node: &str,
        anchor_pin: &str,
        anchor_dir: PinDirection,
    ) -> Option<(String, String, PinDirection, (f32, f32))> {
        let target_dir = match anchor_dir {
            PinDirection::Output => PinDirection::Input,
            PinDirection::Input => PinDirection::Output,
        };
        let radius = 24.0;
        let mut best: Option<(f32, (String, String, PinDirection, (f32, f32)))> = None;
        for node in &self.data.nodes {
            if node.id == anchor_node {
                continue;
            }
            let list = match target_dir {
                PinDirection::Input => &node.inputs,
                PinDirection::Output => &node.outputs,
            };
            for pin in list {
                let valid = match anchor_dir {
                    PinDirection::Output => {
                        can_connect(&self.data, anchor_node, anchor_pin, &node.id, &pin.id)
                    }
                    PinDirection::Input => {
                        can_connect(&self.data, &node.id, &pin.id, anchor_node, anchor_pin)
                    }
                };
                if !valid {
                    continue;
                }
                if let Some(world) = pin_world_position(node, &pin.id, target_dir) {
                    let screen = world_to_screen(world, self.pan, self.zoom);
                    let dist = ((local_cursor.0 - screen.0).powi(2)
                        + (local_cursor.1 - screen.1).powi(2))
                    .sqrt();
                    if dist <= radius && best.as_ref().is_none_or(|(d, _)| dist < *d) {
                        best = Some((dist, (node.id.clone(), pin.id.clone(), target_dir, world)));
                    }
                }
            }
        }
        best.map(|(_, hit)| hit)
    }

    pub(crate) fn commit_edge(
        &mut self,
        from_node: String,
        from_pin: String,
        to_node: String,
        to_pin: String,
        cx: &mut Context<Self>,
    ) {
        if !can_connect(&self.data, &from_node, &from_pin, &to_node, &to_pin) {
            return;
        }
        // Replace existing edge on single-connection pins (UE Blueprint behavior).
        let out_multi = find_pin(&self.data, &from_node, &from_pin, PinDirection::Output)
            .is_some_and(|p| p.multi);
        let in_multi = find_pin(&self.data, &to_node, &to_pin, PinDirection::Input)
            .is_some_and(|p| p.multi);
        let mut removed = Vec::new();
        self.data.edges.retain(|e| {
            let drop_out = !out_multi && e.from_node == from_node && e.from_pin == from_pin;
            let drop_in = !in_multi && e.to_node == to_node && e.to_pin == to_pin;
            if drop_out || drop_in {
                removed.push(e.id.clone());
                false
            } else {
                true
            }
        });
        for edge_id in removed {
            cx.emit(BlueprintEvent::EdgeRemoved(edge_id));
        }
        let edge = BlueprintEdge::new(from_node, from_pin, to_node, to_pin);
        self.selected_edge = Some(edge.id.clone());
        self.data.edges.push(edge.clone());
        cx.emit(BlueprintEvent::EdgeCreated(edge));
        cx.notify();
    }

    pub(crate) fn disconnect_pin(
        &mut self,
        node_id: &str,
        pin_id: &str,
        direction: PinDirection,
        cx: &mut Context<Self>,
    ) {
        let mut removed = Vec::new();
        self.data.edges.retain(|e| {
            let matches = match direction {
                PinDirection::Input => e.to_node == node_id && e.to_pin == pin_id,
                PinDirection::Output => e.from_node == node_id && e.from_pin == pin_id,
            };
            if matches {
                removed.push(e.id.clone());
                false
            } else {
                true
            }
        });
        if !removed.is_empty() {
            for edge_id in removed {
                if self.selected_edge.as_deref() == Some(edge_id.as_str()) {
                    self.selected_edge = None;
                }
                cx.emit(BlueprintEvent::EdgeRemoved(edge_id));
            }
            cx.notify();
        }
    }

    pub(crate) fn remove_edge_by_id(&mut self, edge_id: &str, cx: &mut Context<Self>) {
        let before = self.data.edges.len();
        self.data.edges.retain(|e| e.id != edge_id);
        if self.data.edges.len() != before {
            if self.selected_edge.as_deref() == Some(edge_id) {
                self.selected_edge = None;
            }
            cx.emit(BlueprintEvent::EdgeRemoved(edge_id.to_owned()));
            cx.notify();
        }
    }

    pub(crate) fn remove_node_by_id(&mut self, node_id: &str, cx: &mut Context<Self>) {
        if self
            .data
            .nodes
            .iter()
            .find(|n| n.id == node_id)
            .is_some_and(|n| !n.removable)
        {
            return;
        }
        let before = self.data.nodes.len();
        self.data.nodes.retain(|n| n.id != node_id);
        if self.data.nodes.len() == before {
            return;
        }
        let mut removed_edges = Vec::new();
        self.data.edges.retain(|e| {
            if e.from_node == node_id || e.to_node == node_id {
                removed_edges.push(e.id.clone());
                false
            } else {
                true
            }
        });
        if self.selected_node.as_deref() == Some(node_id) {
            self.selected_node = None;
            cx.emit(BlueprintEvent::SelectNode(None));
        }
        for edge_id in removed_edges {
            if self.selected_edge.as_deref() == Some(edge_id.as_str()) {
                self.selected_edge = None;
            }
            cx.emit(BlueprintEvent::EdgeRemoved(edge_id));
        }
        cx.emit(BlueprintEvent::NodeRemoved(node_id.to_owned()));
        cx.notify();
    }
}
