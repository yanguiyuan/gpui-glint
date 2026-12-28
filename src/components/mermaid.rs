use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use super::{CodeCard, Icon, IconButton, SegmentOption, SegmentedControl};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, ClipboardItem, Context, CursorStyle, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, Pixels, Point, Render, RenderImage, ScrollWheelEvent,
    SharedString, StatefulInteractiveElement, Styled, Task, Window, anchored, canvas, deferred, div,
    img, point, px, rgb, rgba,
};
use image::{Frame, RgbaImage};
use mermaid_rs_renderer::layout::{FlowchartQualityMetrics, flowchart_quality_metrics};
use mermaid_rs_renderer::{
    DiagramKind, Graph, Layout, LayoutConfig, RenderOptions, Theme, compute_layout,
    measure_svg_dimensions, parse_mermaid_strict, render_svg,
};

mod flowchart;
mod sequence;

/// Offline SVG output suitable for export. Syntax coverage follows mermaid-rs-renderer.
#[derive(Clone, Debug)]
pub struct MermaidSvg {
    pub svg: String,
    pub width: f32,
    pub height: f32,
}

/// Parse, lay out, and render a Mermaid source using the Glass palette.
pub fn render_mermaid(source: &str, theme: ThemePreset) -> Result<MermaidSvg, String> {
    if source.len() > 256 * 1024 || source.lines().count() > 2000 {
        return Err("图表过大，请拆分为多个 Mermaid 块".into());
    }
    let parsed = parse_mermaid_strict(source).map_err(|e| e.to_string())?;
    if parsed.graph.nodes.len() > 512 || parsed.graph.edges.len() > 1024 {
        return Err("图表节点或连线过多，请拆分为多个 Mermaid 块".into());
    }
    let p = theme.palette();
    let color = |value| format!("#{value:06x}");
    let mut options = RenderOptions::default();
    options.theme.font_family = "Arial, PingFang SC, Noto Sans CJK SC, sans-serif".into();
    options.theme.background = color(p.surface);
    options.theme.primary_color = color(p.accent_tint);
    options.theme.primary_text_color = color(p.text);
    options.theme.primary_border_color = color(p.accent);
    options.theme.text_color = color(p.text);
    options.theme.line_color = color(p.text_muted);
    options.theme.secondary_color = color(p.surface_subtle);
    options.theme.tertiary_color = color(p.panel);
    options.theme.edge_label_background = color(p.surface);
    options.theme.cluster_background = color(p.panel);
    options.theme.cluster_border = color(p.border);
    options.theme.sequence_actor_fill = color(p.accent_tint);
    options.theme.sequence_actor_border = color(p.accent);
    let (layout, rect_highlights) =
        layout_mermaid(&parsed.graph, &options.theme, &mut options.layout, theme.is_dark());
    let size = measure_svg_dimensions(&layout, &options.layout, None);
    if !size.width.is_finite() || !size.height.is_finite() || size.width <= 0. || size.height <= 0.
    {
        return Err("图表尺寸无效".into());
    }
    let svg = sequence::inject_rect_highlights(
        render_svg(&layout, &options.theme, &options.layout),
        &rect_highlights,
    );
    // Embedded external images are outside the offline component's contract.
    if svg.contains("<image") {
        return Err("离线图表暂不支持 image 节点，请使用文本节点".into());
    }
    Ok(MermaidSvg {
        svg,
        width: size.width,
        height: size.height,
    })
}

fn layout_mermaid(
    graph: &Graph,
    theme: &Theme,
    config: &mut LayoutConfig,
    is_dark: bool,
) -> (Layout, Vec<sequence::RectHighlight>) {
    let mut layout = choose_mermaid_layout(graph, theme, config);
    if layout.kind == DiagramKind::Flowchart && layout.edges.len() <= 96 && layout.nodes.len() <= 96
    {
        flowchart::polish(&mut layout);
        flowchart::compact_ranks(&mut layout, graph.direction, config.rank_spacing);
    }
    let rect_highlights = if layout.kind == DiagramKind::Sequence {
        sequence::polish(&mut layout, graph, theme, is_dark)
    } else {
        Vec::new()
    };
    (layout, rect_highlights)
}

fn choose_mermaid_layout(graph: &Graph, theme: &Theme, config: &mut LayoutConfig) -> Layout {
    let baseline = compute_layout(graph, theme, config);
    // A second layout and pairwise edge comparisons are reserved for bounded flowcharts.
    if graph.kind != DiagramKind::Flowchart
        || !(5..=96).contains(&baseline.edges.len())
        || baseline.nodes.len() > 96
    {
        return baseline;
    }
    let Some(original) = flowchart_quality_metrics(&baseline) else {
        return baseline;
    };
    let original_overlap = overlapping_edge_length(&baseline);
    if original.geometry_debt_count() == 0 && original.crossings == 0 && original_overlap == 0. {
        return baseline;
    }

    // Give long parallel routes more room and spend extra sweeps on ordering each rank.
    let mut alternate_config = config.clone();
    alternate_config.node_spacing = alternate_config.node_spacing.max(88.);
    alternate_config.rank_spacing = alternate_config.rank_spacing.max(60.);
    alternate_config.flowchart.auto_spacing.enabled = false;
    alternate_config.flowchart.order_passes = alternate_config.flowchart.order_passes.max(8);
    alternate_config.flowchart.routing.occupancy_weight = 4.;
    alternate_config.flowchart.routing.turn_penalty = 1.2;
    let alternate = compute_layout(graph, theme, &alternate_config);
    let Some(candidate) = flowchart_quality_metrics(&alternate) else {
        return baseline;
    };
    if candidate.hard_violation_count() <= original.hard_violation_count()
        && candidate.geometry_debt_count() <= original.geometry_debt_count()
        && route_cost(candidate, overlapping_edge_length(&alternate))
            < route_cost(original, original_overlap)
    {
        *config = alternate_config;
        alternate
    } else {
        baseline
    }
}

fn route_cost(metrics: FlowchartQualityMetrics, overlap: f32) -> f32 {
    // Charge for retraced segments and absolute length as well as the renderer's
    // crossing, bend, and detour penalties.
    metrics.quality_score + overlap + 0.05 * metrics.path_length
}

fn overlapping_edge_length(layout: &Layout) -> f32 {
    let mut length = 0.;
    for (index, edge) in layout.edges.iter().enumerate() {
        for other in &layout.edges[index + 1..] {
            for &[(ax, ay), (bx, by)] in edge.points.array_windows() {
                for &[(cx, cy), (dx, dy)] in other.points.array_windows() {
                    length += shared_segment_length((ax, bx), (cx, dx), (ay, by), (cy, dy));
                    length += shared_segment_length((ay, by), (cy, dy), (ax, bx), (cx, dx));
                }
            }
        }
    }
    length
}

fn shared_segment_length(
    (a, b): (f32, f32),
    (c, d): (f32, f32),
    (fixed_a, fixed_b): (f32, f32),
    (fixed_c, fixed_d): (f32, f32),
) -> f32 {
    const EPSILON: f32 = 0.1;
    if (fixed_a - fixed_b).abs() > EPSILON
        || (fixed_c - fixed_d).abs() > EPSILON
        || (fixed_a - fixed_c).abs() > EPSILON
    {
        return 0.;
    }
    (a.max(b).min(c.max(d)) - a.min(b).max(c.min(d))).max(0.)
}

const MIN_ZOOM: f32 = 0.15;
const MAX_ZOOM: f32 = 6.0;
const MIN_RASTER_SCALE: f32 = 0.5;
const MAX_RASTER_SCALE: f32 = 8.0;
const MAX_RASTER_SIDE: f32 = 6144.0;
const MAX_RASTER_PIXELS: f32 = 24_000_000.0;

struct DiagramImage {
    svg: MermaidSvg,
    image: Arc<RenderImage>,
    raster_scale: f32,
    png: Arc<[u8]>,
}

fn clamp_raster_scale(width: f32, height: f32, requested: f32) -> f32 {
    let w = width.max(1.0);
    let h = height.max(1.0);
    let max_side_scale = MAX_RASTER_SIDE / w.max(h);
    let max_area_scale = (MAX_RASTER_PIXELS / (w * h)).sqrt();
    let upper = max_side_scale.min(max_area_scale).min(MAX_RASTER_SCALE);
    if upper <= 0.01 {
        return 0.01;
    }
    requested.min(upper).max(MIN_RASTER_SCALE.min(upper))
}

fn rasterize_pixmap(
    svg: &MermaidSvg,
    requested_scale: f32,
    encode_png: bool,
) -> Result<(Arc<RenderImage>, f32, Option<Arc<[u8]>>), String> {
    let scale = clamp_raster_scale(svg.width, svg.height, requested_scale);
    static FONTS: LazyLock<Arc<resvg::usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut fonts = resvg::usvg::fontdb::Database::new();
        fonts.load_system_fonts();
        Arc::new(fonts)
    });
    let options = resvg::usvg::Options {
        fontdb: FONTS.clone(),
        ..Default::default()
    };
    let tree =
        resvg::usvg::Tree::from_data(svg.svg.as_bytes(), &options).map_err(|e| e.to_string())?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(
        (tree.size().width() * scale).ceil().max(1.) as u32,
        (tree.size().height() * scale).ceil().max(1.) as u32,
    )
    .ok_or("图表图像尺寸超出限制")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let (width, height) = (pixmap.width(), pixmap.height());
    let png = if encode_png {
        Some(
            pixmap
                .encode_png()
                .map_err(|error| error.to_string())?
                .into(),
        )
    } else {
        None
    };
    let mut pixels = pixmap.take();
    // tiny-skia uses premultiplied RGBA; GPUI's RenderImage expects straight BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = pixel[3] as u32;
        if alpha > 0 {
            for channel in &mut pixel[..3] {
                *channel = ((*channel as u32 * 255 / alpha).min(255)) as u8;
            }
        }
        pixel.swap(0, 2);
    }
    let buffer = RgbaImage::from_raw(width, height, pixels).ok_or("无法创建图表图像")?;
    Ok((
        Arc::new(RenderImage::new(vec![Frame::new(buffer)])),
        scale,
        png,
    ))
}

fn rasterize(svg: MermaidSvg) -> Result<DiagramImage, String> {
    let (image, raster_scale, png) = rasterize_pixmap(&svg, 2.0, true)?;
    Ok(DiagramImage {
        svg,
        image,
        raster_scale,
        png: png.unwrap_or_else(|| Arc::from([])),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum FitMode {
    FitWidth,
    FitContain,
    Manual(f32),
}

#[derive(Clone, Copy, Debug)]
struct ViewportState {
    mode: FitMode,
    pan: Point<f32>,
    dragging: Option<(Point<Pixels>, Point<f32>)>,
}

impl Default for ViewportState {
    fn default() -> Self {
        Self {
            mode: FitMode::FitWidth,
            pan: point(0., 0.),
            dragging: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ResolvedViewport {
    scale: f32,
    display_w: f32,
    display_h: f32,
    offset_x: f32,
    offset_y: f32,
    overflows: bool,
}

impl ViewportState {
    fn resolve(
        &self,
        svg_w: f32,
        svg_h: f32,
        vp_w: f32,
        vp_h: f32,
        max_auto_scale: f32,
    ) -> ResolvedViewport {
        let svg_w = svg_w.max(1.0);
        let svg_h = svg_h.max(1.0);
        let vp_w = vp_w.max(1.0);
        let vp_h = vp_h.max(1.0);
        let scale = match self.mode {
            FitMode::FitWidth => (vp_w / svg_w).clamp(MIN_ZOOM, max_auto_scale),
            FitMode::FitContain => (vp_w / svg_w)
                .min(vp_h / svg_h)
                .clamp(MIN_ZOOM, max_auto_scale),
            FitMode::Manual(zoom) => zoom.clamp(MIN_ZOOM, MAX_ZOOM),
        };
        let display_w = svg_w * scale;
        let display_h = svg_h * scale;
        let base_x = (vp_w - display_w) * 0.5;
        let base_y = if display_h <= vp_h {
            (vp_h - display_h) * 0.5
        } else {
            0.0
        };
        let (offset_x, offset_y) =
            clamp_offsets(base_x + self.pan.x, base_y + self.pan.y, base_x, base_y, display_w, display_h, vp_w, vp_h);
        let overflows = display_w > vp_w + 1.0 || display_h > vp_h + 1.0;
        ResolvedViewport {
            scale,
            display_w,
            display_h,
            offset_x,
            offset_y,
            overflows,
        }
    }

    fn set_mode(&mut self, mode: FitMode) {
        self.mode = mode;
        self.pan = point(0., 0.);
        self.dragging = None;
    }

    fn zoom_to(
        &mut self,
        new_scale: f32,
        svg_w: f32,
        svg_h: f32,
        vp_w: f32,
        vp_h: f32,
        max_auto_scale: f32,
    ) {
        let old = self.resolve(svg_w, svg_h, vp_w, vp_h, max_auto_scale);
        let target = new_scale.clamp(MIN_ZOOM, MAX_ZOOM);
        let cx = vp_w * 0.5;
        let cy = vp_h * 0.5;
        let ux = (cx - old.offset_x) / old.scale.max(0.01);
        let uy = (cy - old.offset_y) / old.scale.max(0.01);
        let new_w = svg_w * target;
        let new_h = svg_h * target;
        let new_base_x = (vp_w - new_w) * 0.5;
        let new_base_y = if new_h <= vp_h {
            (vp_h - new_h) * 0.5
        } else {
            0.0
        };
        let desired_x = cx - ux * target;
        let desired_y = cy - uy * target;
        let (clamped_x, clamped_y) = clamp_offsets(
            desired_x, desired_y, new_base_x, new_base_y, new_w, new_h, vp_w, vp_h,
        );
        self.mode = FitMode::Manual(target);
        self.pan = point(clamped_x - new_base_x, clamped_y - new_base_y);
    }
}

#[allow(clippy::too_many_arguments)]
fn clamp_offsets(
    x: f32,
    y: f32,
    base_x: f32,
    base_y: f32,
    display_w: f32,
    display_h: f32,
    vp_w: f32,
    vp_h: f32,
) -> (f32, f32) {
    let keep = 64.0_f32.min(display_w * 0.5).min(vp_w * 0.5);
    let keep_y = 64.0_f32.min(display_h * 0.5).min(vp_h * 0.5);
    let min_x = (keep - display_w).min(base_x);
    let max_x = (vp_w - keep).max(base_x);
    let min_y = (keep_y - display_h).min(base_y);
    let max_y = (vp_h - keep_y).max(base_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

/// Host notifications; the diagram does not display action feedback internally.
#[derive(Clone, Debug)]
pub enum MermaidEvent {
    SourceCopied(SharedString),
    PngExported(std::path::PathBuf),
    ExportFailed(SharedString),
}

/// A reusable native Mermaid view. Source changes are debounced and rendered off the UI thread.
/// It retains only the current image; stale jobs cannot replace a newer source or theme.
pub struct MermaidDiagram {
    source: SharedString,
    theme: Option<ThemePreset>,
    rendered_theme: Option<ThemePreset>,
    result: Option<Result<DiagramImage, String>>,
    task: Option<Task<()>>,
    reraster_task: Option<Task<()>>,
    pending_raster_scale: Option<f32>,
    revision: u64,
    max_height: f32,
    source_view: bool,
    source_editor: Option<Entity<CodeCard>>,
    external_editor: bool,
    focus: Option<FocusHandle>,
    fs_focus: Option<FocusHandle>,
    fs_origin: Option<FocusHandle>,
    hovered: bool,
    menu_open: bool,
    exporting: bool,
    export_task: Option<Task<()>>,
    viewport_width: f32,
    inline_view: ViewportState,
    fullscreen: bool,
    fs_view: ViewportState,
}
impl EventEmitter<MermaidEvent> for MermaidDiagram {}
impl MermaidDiagram {
    pub fn new(source: impl Into<SharedString>) -> Self {
        Self {
            source: source.into(),
            theme: None,
            rendered_theme: None,
            result: None,
            task: None,
            reraster_task: None,
            pending_raster_scale: None,
            revision: 0,
            max_height: 480.,
            source_view: false,
            source_editor: None,
            external_editor: false,
            focus: None,
            fs_focus: None,
            fs_origin: None,
            hovered: false,
            menu_open: false,
            exporting: false,
            export_task: None,
            viewport_width: 680.,
            inline_view: ViewportState::default(),
            fullscreen: false,
            fs_view: ViewportState::default(),
        }
    }
    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }
    pub fn max_height(mut self, height: f32) -> Self {
        self.max_height = height.max(32.);
        self
    }
    /// Supply an editor owned by the host to keep its edit events, history, and read-only policy.
    /// Without one, the source view is read-only.
    pub fn source_editor(mut self, editor: Entity<CodeCard>) -> Self {
        self.source_editor = Some(editor);
        self.external_editor = true;
        self
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn svg(&self) -> Option<&str> {
        self.result
            .as_ref()?
            .as_ref()
            .ok()
            .map(|r| r.svg.svg.as_str())
    }
    /// PNG of the current rendered diagram, without the component controls.
    pub fn png(&self) -> Option<&[u8]> {
        self.result.as_ref()?.as_ref().ok().map(|r| r.png.as_ref())
    }
    pub fn error(&self) -> Option<&str> {
        self.result.as_ref()?.as_ref().err().map(String::as_str)
    }
    pub fn set_source(&mut self, source: impl Into<SharedString>, cx: &mut Context<Self>) {
        let source = source.into();
        if self.source != source {
            self.source = source;
            if !self.external_editor
                && let Some(editor) = &self.source_editor
            {
                editor.update(cx, |editor, cx| editor.set_content(self.source.clone(), cx));
            }
            self.invalidate(cx);
        }
    }
    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            self.rendered_theme = Some(theme);
            if let Some(editor) = &self.source_editor {
                editor.update(cx, |editor, cx| editor.set_theme(theme, cx));
            }
            self.invalidate(cx);
        }
    }
    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            if let Some(editor) = &self.source_editor {
                editor.update(cx, |editor, cx| editor.clear_theme(cx));
            }
            let effective = crate::theme::active_theme(cx);
            if self.rendered_theme.replace(effective) != Some(effective) {
                self.invalidate(cx);
            } else {
                cx.notify();
            }
        }
    }
    fn invalidate(&mut self, cx: &mut Context<Self>) {
        self.revision += 1;
        self.task = None;
        self.reraster_task = None;
        self.pending_raster_scale = None;
        self.result = None;
        self.inline_view = ViewportState::default();
        self.fs_view = ViewportState::default();
        cx.notify();
    }
    fn open_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(result)) = &self.result else {
            return;
        };
        let tall = result.svg.height > result.svg.width * 1.4;
        self.fs_view = ViewportState {
            mode: if tall {
                FitMode::FitWidth
            } else {
                FitMode::FitContain
            },
            pan: point(0., 0.),
            dragging: None,
        };
        self.fullscreen = true;
        self.menu_open = false;
        self.fs_origin = window.focused(cx);
        let fs_focus = self
            .fs_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        window.focus(&fs_focus, cx);
        cx.notify();
    }
    fn close_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.fullscreen {
            return;
        }
        self.fullscreen = false;
        self.fs_view.dragging = None;
        if let Some(origin) = self.fs_origin.take() {
            window.focus(&origin, cx);
        }
        cx.notify();
    }
    fn maybe_schedule_reraster(&mut self, display_scale: f32, dpi: f32, cx: &mut Context<Self>) {
        let Some(Ok(result)) = &self.result else {
            return;
        };
        let desired = clamp_raster_scale(
            result.svg.width,
            result.svg.height,
            (display_scale * dpi).max(1.0),
        );
        let current = result.raster_scale;
        let needs_update = desired > current * 1.25 || desired < current * 0.55;
        if !needs_update {
            return;
        }
        if let Some(pending) = self.pending_raster_scale
            && (pending - desired).abs() <= desired * 0.1
        {
            return;
        }
        let svg = result.svg.clone();
        let revision = self.revision;
        self.pending_raster_scale = Some(desired);
        let timer = cx.background_executor().timer(Duration::from_millis(140));
        let work = cx.background_executor().spawn(async move {
            timer.await;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                rasterize_pixmap(&svg, desired, false)
            }))
            .ok()
            .and_then(|res| res.ok())
        });
        self.reraster_task = Some(cx.spawn(async move |this, cx| {
            let rendered = work.await;
            let _ = this.update(cx, |this, cx| {
                this.reraster_task = None;
                this.pending_raster_scale = None;
                if this.revision == revision
                    && let (Some((image, scale, _)), Some(Ok(result))) =
                        (rendered, this.result.as_mut())
                {
                    result.image = image;
                    result.raster_scale = scale;
                    cx.notify();
                }
            });
        }));
    }
    fn inline_viewport_metrics(&self, svg: &MermaidSvg) -> (f32, f32, ResolvedViewport) {
        let vp_w = self.viewport_width.max(120.);
        let provisional = self
            .inline_view
            .resolve(svg.width, svg.height, vp_w, self.max_height, 1.0);
        let vp_h = provisional
            .display_h
            .max(svg.height)
            .min(self.max_height)
            .max(32.);
        let resolved = self
            .inline_view
            .resolve(svg.width, svg.height, vp_w, vp_h, 1.0);
        (vp_w, vp_h, resolved)
    }
    fn fullscreen_canvas_size(window: &Window) -> (f32, f32) {
        let viewport = window.viewport_size();
        let canvas_w = (f32::from(viewport.width) - 48.).max(200.);
        let canvas_h = (f32::from(viewport.height) - 96.).max(160.);
        (canvas_w, canvas_h)
    }
    fn render_fullscreen_lightbox(
        &mut self,
        image: Arc<RenderImage>,
        svg_w: f32,
        svg_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = crate::theme::resolve_theme(self.theme, cx).palette();
        let viewport = window.viewport_size();
        let (canvas_w, canvas_h) = Self::fullscreen_canvas_size(window);
        let resolved = self.fs_view.resolve(svg_w, svg_h, canvas_w, canvas_h, 2.0);
        let zoom_pct = (resolved.scale * 100.0).round() as i32;
        let dim_label = format!("{} × {}", svg_w.round() as i32, svg_h.round() as i32);
        let rerastering = self.reraster_task.is_some();
        let fs_focus = self
            .fs_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let dragging = self.fs_view.dragging.is_some();
        let fs_mode = self.fs_view.mode;
        let exporting = self.exporting;

        let pill_btn = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded(px(6.))
                .text_size(px(12.))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .bg(if active {
                    rgba(0xffffff26)
                } else {
                    rgba(0x00000000)
                })
                .text_color(rgb(0xf2f2f7))
                .cursor_pointer()
                .hover(|s| s.bg(rgba(0xffffff1f)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(label)
        };

        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px_4()
            .h(px(56.))
            .flex_shrink_0()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .rounded(px(999.))
                    .bg(rgba(0x161b24e8))
                    .border_1()
                    .border_color(rgba(0xffffff24))
                    .text_size(px(12.))
                    .text_color(rgb(0xd0d7e2))
                    .child("Mermaid")
                    .child(div().text_color(rgba(0xffffff55)).child("·"))
                    .child(dim_label)
                    .when(rerastering, |el| {
                        el.child(div().text_color(rgba(0xffffff55)).child("·"))
                            .child(div().text_color(rgb(0x9ec5fe)).child("高清重绘中…"))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded(px(999.))
                    .bg(rgba(0x161b24e8))
                    .border_1()
                    .border_color(rgba(0xffffff24))
                    .shadow_lg()
                    .child(
                        pill_btn("mermaid-fs-zoom-out", "−", false).on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                let (cw, ch) = Self::fullscreen_canvas_size(window);
                                let current = this
                                    .fs_view
                                    .resolve(svg_w, svg_h, cw, ch, 2.0)
                                    .scale;
                                this.fs_view
                                    .zoom_to(current / 1.25, svg_w, svg_h, cw, ch, 2.0);
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        div()
                            .id("mermaid-fs-zoom-pct")
                            .px_2()
                            .py_1()
                            .rounded(px(6.))
                            .min_w(px(50.))
                            .flex()
                            .justify_center()
                            .text_size(px(12.))
                            .text_color(rgb(0xf2f2f7))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff1f)))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.fs_view.set_mode(FitMode::Manual(1.0));
                                cx.notify();
                            }))
                            .child(format!("{zoom_pct}%")),
                    )
                    .child(
                        pill_btn("mermaid-fs-zoom-in", "+", false).on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                let (cw, ch) = Self::fullscreen_canvas_size(window);
                                let current = this
                                    .fs_view
                                    .resolve(svg_w, svg_h, cw, ch, 2.0)
                                    .scale;
                                this.fs_view
                                    .zoom_to(current * 1.25, svg_w, svg_h, cw, ch, 2.0);
                                cx.notify();
                            },
                        )),
                    )
                    .child(div().w(px(1.)).h(px(14.)).mx_1().bg(rgba(0xffffff24)))
                    .child(
                        pill_btn(
                            "mermaid-fs-fit-contain",
                            "适应窗口",
                            fs_mode == FitMode::FitContain,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.fs_view.set_mode(FitMode::FitContain);
                            cx.notify();
                        })),
                    )
                    .child(
                        pill_btn(
                            "mermaid-fs-fit-width",
                            "适应宽度",
                            fs_mode == FitMode::FitWidth,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.fs_view.set_mode(FitMode::FitWidth);
                            cx.notify();
                        })),
                    )
                    .child(
                        pill_btn(
                            "mermaid-fs-actual",
                            "1:1",
                            matches!(fs_mode, FitMode::Manual(z) if (z - 1.0).abs() < 0.01),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.fs_view.set_mode(FitMode::Manual(1.0));
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded(px(999.))
                    .bg(rgba(0x161b24e8))
                    .border_1()
                    .border_color(rgba(0xffffff24))
                    .shadow_lg()
                    .child(
                        div()
                            .id("mermaid-fs-export")
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(if exporting { 0x8e96a4 } else { 0xf2f2f7 }))
                            .when(!exporting, |el| {
                                el.cursor_pointer().hover(|s| s.bg(rgba(0xffffff1f)))
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.export_png(cx);
                            }))
                            .child(Icon::Download.render(13.))
                            .child(if exporting { "导出中…" } else { "导出 PNG" }),
                    )
                    .child(
                        div()
                            .id("mermaid-fs-close")
                            .flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_1()
                            .rounded(px(6.))
                            .text_size(px(12.))
                            .text_color(rgb(0xf2f2f7))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff1f)))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_fullscreen(window, cx);
                            }))
                            .child(Icon::Close.render(13.))
                            .child("关闭"),
                    ),
            );

        let canvas_stage = div()
            .id("mermaid-fs-stage")
            .relative()
            .w(px(canvas_w))
            .h(px(canvas_h))
            .overflow_hidden()
            .rounded(px(10.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgba(0xffffff22))
            .shadow_lg()
            .cursor(if dragging {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.fs_view.dragging = Some((event.position, this.fs_view.pan));
                    cx.notify();
                }),
            )
            .child(
                img(image)
                    .absolute()
                    .left(px(resolved.offset_x))
                    .top(px(resolved.offset_y))
                    .w(px(resolved.display_w))
                    .h(px(resolved.display_h)),
            );

        deferred(
            anchored().position(point(px(0.), px(0.))).child(
                div()
                    .id("mermaid-fullscreen-lightbox")
                    .debug_selector(|| "mermaid-fullscreen-lightbox".into())
                    .w(viewport.width)
                    .h(viewport.height)
                    .bg(rgba(0x0b0f17e6))
                    .occlude()
                    .flex()
                    .flex_col()
                    .items_center()
                    .track_focus(&fs_focus)
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        let (cw, ch) = Self::fullscreen_canvas_size(window);
                        match event.keystroke.key.as_str() {
                            "escape" => {
                                window.prevent_default();
                                cx.stop_propagation();
                                this.close_fullscreen(window, cx);
                            }
                            "=" | "+" => {
                                let current =
                                    this.fs_view.resolve(svg_w, svg_h, cw, ch, 2.0).scale;
                                this.fs_view
                                    .zoom_to(current * 1.25, svg_w, svg_h, cw, ch, 2.0);
                                cx.stop_propagation();
                                cx.notify();
                            }
                            "-" => {
                                let current =
                                    this.fs_view.resolve(svg_w, svg_h, cw, ch, 2.0).scale;
                                this.fs_view
                                    .zoom_to(current / 1.25, svg_w, svg_h, cw, ch, 2.0);
                                cx.stop_propagation();
                                cx.notify();
                            }
                            "0" => {
                                this.fs_view.set_mode(FitMode::FitContain);
                                cx.stop_propagation();
                                cx.notify();
                            }
                            "1" => {
                                this.fs_view.set_mode(FitMode::Manual(1.0));
                                cx.stop_propagation();
                                cx.notify();
                            }
                            _ => {}
                        }
                    }))
                    .on_scroll_wheel(cx.listener(
                        move |this, event: &ScrollWheelEvent, window, cx| {
                            cx.stop_propagation();
                            let dy = f32::from(event.delta.pixel_delta(px(20.)).y);
                            if dy.abs() > 0.1 {
                                let (cw, ch) = Self::fullscreen_canvas_size(window);
                                let current =
                                    this.fs_view.resolve(svg_w, svg_h, cw, ch, 2.0).scale;
                                let factor = (1.0 + dy * 0.004).clamp(0.8, 1.25);
                                this.fs_view
                                    .zoom_to(current * factor, svg_w, svg_h, cw, ch, 2.0);
                                cx.notify();
                            }
                        },
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_fullscreen(window, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if let Some((start_pos, start_pan)) = this.fs_view.dragging {
                            if event.dragging() {
                                this.fs_view.pan = point(
                                    start_pan.x + f32::from(event.position.x - start_pos.x),
                                    start_pan.y + f32::from(event.position.y - start_pos.y),
                                );
                                cx.notify();
                            } else {
                                this.fs_view.dragging = None;
                            }
                            cx.stop_propagation();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if this.fs_view.dragging.take().is_some() {
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if this.fs_view.dragging.take().is_some() {
                                cx.notify();
                            }
                        }),
                    )
                    .child(toolbar)
                    .child(canvas_stage)
                    .child(
                        div()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .text_size(px(11.))
                            .text_color(rgba(0xffffff88))
                            .child("拖拽平移 · 滚轮缩放 · +/- 缩放 · 0 适应窗口 · 1 原始大小 · Esc 退出"),
                    ),
            ),
        )
        .with_priority(90)
    }
    fn export_png(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(result)) = &self.result else {
            return;
        };
        if self.exporting {
            return;
        }
        let png = result.png.clone();
        let directory = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let picker = cx.prompt_for_new_path(&directory, Some("mermaid.png"));
        self.exporting = true;
        self.export_task = Some(cx.spawn(async move |this, cx| {
            let outcome = match picker.await {
                Ok(Ok(Some(path))) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            std::fs::write(&path, &png)
                                .map(|_| MermaidEvent::PngExported(path))
                                .unwrap_or_else(|error| {
                                    MermaidEvent::ExportFailed(error.to_string().into())
                                })
                        })
                        .await,
                ),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(MermaidEvent::ExportFailed(error.to_string().into())),
                Err(error) => Some(MermaidEvent::ExportFailed(
                    format!("文件选择器异常：{error}").into(),
                )),
            };
            let _ = this.update(cx, |this, cx| {
                this.exporting = false;
                if let Some(event) = outcome {
                    cx.emit(event);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn start(&mut self, cx: &mut Context<Self>) {
        if self.task.is_some() || self.result.is_some() {
            return;
        }
        let source = self.source.clone();
        let theme = crate::theme::resolve_theme(self.theme, cx);
        self.rendered_theme = Some(theme);
        let revision = self.revision;
        let timer = cx.background_executor().timer(Duration::from_millis(150));
        let work = cx.background_executor().spawn(async move {
            timer.await;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render_mermaid(&source, theme).and_then(|svg| rasterize(svg))
            }))
            .unwrap_or_else(|_| Err("图表渲染失败，请检查 Mermaid 语法".into()))
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.revision == revision {
                    this.result = Some(result);
                    cx.notify();
                }
            });
        }));
    }
}
impl Render for MermaidDiagram {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        if self
            .rendered_theme
            .replace(theme)
            .is_some_and(|prev| prev != theme)
        {
            self.invalidate(cx);
        }
        self.start(cx);
        let focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let override_theme = self.theme;
        let editor = self
            .source_editor
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    let card = CodeCard::new(cx, "mermaid", self.source.clone()).read_only(true);
                    if let Some(theme) = override_theme {
                        card.theme(theme)
                    } else {
                        card
                    }
                })
            })
            .clone();
        let entity = cx.entity();
        let switch =
            SegmentedControl::new([SegmentOption::new("渲染"), SegmentOption::new("源码")])
                .selected(usize::from(self.source_view))
                .tinted()
                .on_change(move |index, window, cx| {
                    entity.update(cx, |this, cx| {
                        this.source_view = index == 1;
                        if this.source_view {
                            window
                                .focus(&this.source_editor.as_ref().unwrap().focus_handle(cx), cx);
                        } else {
                            window.focus(this.focus.as_ref().unwrap(), cx);
                        }
                        cx.notify();
                    });
                })
                .render();
        let p = theme.palette();

        let rendered_info = match &self.result {
            Some(Ok(result)) => {
                let (vp_w, vp_h, inline_resolved) = self.inline_viewport_metrics(&result.svg);
                let active_scale = if self.fullscreen {
                    let (cw, ch) = Self::fullscreen_canvas_size(window);
                    self.fs_view
                        .resolve(result.svg.width, result.svg.height, cw, ch, 2.0)
                        .scale
                } else {
                    inline_resolved.scale
                };
                Some((
                    result.image.clone(),
                    result.svg.width,
                    result.svg.height,
                    vp_w,
                    vp_h,
                    inline_resolved,
                    active_scale,
                ))
            }
            _ => None,
        };
        if let Some((_, _, _, _, _, _, active_scale)) = &rendered_info
            && !self.source_view
        {
            self.maybe_schedule_reraster(*active_scale, window.scale_factor(), cx);
        }

        let show_controls = self.hovered || self.menu_open || self.source_view;

        // A column keeps the image's percentage width from changing its measured
        // block height after layout, which would overlap following document blocks.
        let mut frame = div()
            .id("glass-mermaid")
            .debug_selector(|| "mermaid-frame".into())
            .track_focus(&focus)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .p_3()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .on_hover(cx.listener(|this, hovered, _, cx| {
                if this.hovered != *hovered {
                    this.hovered = *hovered;
                    cx.notify();
                }
            }));
        let mut more = div().relative().child(
            IconButton::new(Icon::More, "Mermaid 更多")
                .render()
                .opacity(if show_controls { 1. } else { 0. })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.menu_open = !this.menu_open;
                    cx.notify();
                })),
        );
        if self.menu_open {
            let available = self.png().is_some() && !self.exporting;
            let mut menu = div()
                .p_1()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            for (index, label, icon, enabled) in [
                (0, "复制源码", Icon::Copy, true),
                (
                    1,
                    if self.exporting {
                        "正在导出…"
                    } else {
                        "导出为 PNG…"
                    },
                    Icon::Download,
                    available,
                ),
            ] {
                menu = menu.child(
                    div()
                        .id(("mermaid-action", index as usize))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_2()
                        .rounded(px(5.))
                        .text_size(px(12.))
                        .text_color(rgb(if enabled { p.text } else { p.text_muted }))
                        .when(enabled, |el| {
                            el.cursor_pointer().hover(move |s| s.bg(rgb(p.accent_tint)))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if !enabled {
                                return;
                            }
                            this.menu_open = false;
                            if index == 0 {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    this.source.to_string(),
                                ));
                                cx.emit(MermaidEvent::SourceCopied(this.source.clone()));
                            } else {
                                this.export_png(cx);
                            }
                            cx.notify();
                        }))
                        .child(icon.render(14.))
                        .child(label),
                );
            }
            // Outside-click bounds include the trigger so a second click closes the menu.
            more = more.child(
                deferred(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .w(px(180.))
                        .pt(px(36.))
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.menu_open = false;
                            cx.notify();
                        }))
                        .child(menu),
                )
                .with_priority(10),
            );
        }

        let mut right_bar = div().flex().items_center().gap_1();
        if !self.source_view
            && let Some((_, svg_w, svg_h, vp_w, vp_h, inline_resolved, _)) = &rendered_info
        {
            let svg_w = *svg_w;
            let svg_h = *svg_h;
            let vp_w = *vp_w;
            let vp_h = *vp_h;
            let zoom_pct = (inline_resolved.scale * 100.0).round() as i32;
            let is_fit_width = self.inline_view.mode == FitMode::FitWidth;
            let is_fit_contain = self.inline_view.mode == FitMode::FitContain;
            let show_inline_tools = show_controls || inline_resolved.overflows;

            let tool_btn = |id: &'static str, active: bool| {
                div()
                    .id(id)
                    .h(px(24.))
                    .px_1p5()
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .font_weight(if active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .bg(rgb(if active { p.accent_tint } else { p.surface_subtle }))
                    .text_color(rgb(if active { p.accent } else { p.text_muted }))
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgb(p.accent_tint)).text_color(rgb(p.text)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            };

            let inline_tools = div()
                .flex()
                .items_center()
                .gap_1()
                .opacity(if show_inline_tools { 1. } else { 0. })
                .child(
                    tool_btn("mermaid-zoom-out", false)
                        .min_w(px(22.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let current = this
                                .inline_view
                                .resolve(svg_w, svg_h, vp_w, vp_h, 1.0)
                                .scale;
                            this.inline_view
                                .zoom_to(current / 1.25, svg_w, svg_h, vp_w, vp_h, 1.0);
                            cx.notify();
                        }))
                        .child("−"),
                )
                .child(
                    tool_btn("mermaid-zoom-reset", false)
                        .min_w(px(42.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.inline_view.set_mode(FitMode::FitWidth);
                            cx.notify();
                        }))
                        .child(format!("{zoom_pct}%")),
                )
                .child(
                    tool_btn("mermaid-zoom-in", false)
                        .min_w(px(22.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let current = this
                                .inline_view
                                .resolve(svg_w, svg_h, vp_w, vp_h, 1.0)
                                .scale;
                            this.inline_view
                                .zoom_to(current * 1.25, svg_w, svg_h, vp_w, vp_h, 1.0);
                            cx.notify();
                        }))
                        .child("+"),
                )
                .child(
                    tool_btn("mermaid-fit-width", is_fit_width)
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.inline_view.set_mode(FitMode::FitWidth);
                            cx.notify();
                        }))
                        .child("适应宽度"),
                )
                .child(
                    tool_btn("mermaid-fit-contain", is_fit_contain)
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.inline_view.set_mode(FitMode::FitContain);
                            cx.notify();
                        }))
                        .child("完整"),
                )
                .child(
                    tool_btn("mermaid-fullscreen", false)
                        .gap_1()
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_fullscreen(window, cx);
                        }))
                        .child(Icon::Expand.render(12.))
                        .child("全屏"),
                );
            right_bar = right_bar.child(inline_tools);
        }
        right_bar = right_bar.child(more);

        frame = frame.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(30.))
                .flex_shrink_0()
                .mb_3()
                .child(div().when(show_controls, |el| el.child(switch)))
                .child(right_bar),
        );
        if self.source_view {
            return frame.child(editor);
        }
        match rendered_info {
            Some((image, svg_w, svg_h, vp_w, vp_h, inline_resolved, _)) => {
                let dragging = self.inline_view.dragging.is_some();
                let measure_entity = cx.entity();
                let prev_width = self.viewport_width;
                let width_probe = canvas(
                    move |bounds, window, cx| {
                        let w = f32::from(bounds.size.width);
                        if w > 32. && (w - prev_width).abs() > 1.0 {
                            let entity = measure_entity.clone();
                            window.defer(cx, move |_, cx| {
                                entity.update(cx, |this, cx| {
                                    if (this.viewport_width - w).abs() > 1.0 {
                                        this.viewport_width = w;
                                        cx.notify();
                                    }
                                });
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full();

                let mut viewport_el = div()
                    .id("mermaid-viewport")
                    .debug_selector(|| "mermaid-image".into())
                    .relative()
                    .w_full()
                    .h(px(vp_h))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .rounded(px(6.))
                    .cursor(if dragging {
                        CursorStyle::ClosedHand
                    } else if inline_resolved.overflows
                        || matches!(self.inline_view.mode, FitMode::Manual(_))
                    {
                        CursorStyle::OpenHand
                    } else {
                        CursorStyle::PointingHand
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if event.click_count >= 2 {
                                this.inline_view.dragging = None;
                                this.open_fullscreen(window, cx);
                            } else {
                                this.inline_view.dragging =
                                    Some((event.position, this.inline_view.pan));
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if let Some((start_pos, start_pan)) = this.inline_view.dragging {
                            if event.dragging() {
                                this.inline_view.pan = point(
                                    start_pan.x + f32::from(event.position.x - start_pos.x),
                                    start_pan.y + f32::from(event.position.y - start_pos.y),
                                );
                                cx.notify();
                            } else {
                                this.inline_view.dragging = None;
                            }
                            cx.stop_propagation();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if this.inline_view.dragging.take().is_some() {
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if this.inline_view.dragging.take().is_some() {
                                cx.notify();
                            }
                        }),
                    )
                    .on_scroll_wheel(cx.listener(
                        move |this, event: &ScrollWheelEvent, _, cx| {
                            if !(event.modifiers.control || event.modifiers.platform) {
                                return;
                            }
                            cx.stop_propagation();
                            let dy = f32::from(event.delta.pixel_delta(px(20.)).y);
                            if dy.abs() > 0.1 {
                                let current = this
                                    .inline_view
                                    .resolve(svg_w, svg_h, vp_w, vp_h, 1.0)
                                    .scale;
                                let factor = (1.0 + dy * 0.004).clamp(0.8, 1.25);
                                this.inline_view.zoom_to(
                                    current * factor,
                                    svg_w,
                                    svg_h,
                                    vp_w,
                                    vp_h,
                                    1.0,
                                );
                                cx.notify();
                            }
                        },
                    ))
                    .child(width_probe)
                    .child(
                        img(image.clone())
                            .absolute()
                            .left(px(inline_resolved.offset_x))
                            .top(px(inline_resolved.offset_y))
                            .w(px(inline_resolved.display_w))
                            .h(px(inline_resolved.display_h)),
                    );

                if inline_resolved.overflows || self.hovered {
                    let hint_text = if inline_resolved.overflows {
                        "拖拽平移 · Ctrl+滚轮缩放 · 双击全屏"
                    } else {
                        "双击全屏查看"
                    };
                    viewport_el = viewport_el.child(
                        div()
                            .absolute()
                            .right_2()
                            .bottom_2()
                            .px_2()
                            .py_0p5()
                            .rounded(px(999.))
                            .bg(rgb(p.surface_subtle))
                            .border_1()
                            .border_color(rgb(p.border))
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .opacity(if self.hovered { 0.95 } else { 0.72 })
                            .child(hint_text),
                    );
                }

                frame = frame.child(viewport_el);

                if self.fullscreen {
                    frame = frame.child(self.render_fullscreen_lightbox(
                        image, svg_w, svg_h, window, cx,
                    ));
                }
            }
            None => match &self.result {
                Some(Err(error)) => {
                    frame = frame
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(theme.tokens().danger_hover))
                                .child("Mermaid 无法渲染"),
                        )
                        .child(
                            div()
                                .mt_2()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child(error.clone()),
                        );
                }
                _ => {
                    frame = frame.child(
                        div()
                            .py_4()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child("正在渲染图表…"),
                    );
                }
            },
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_flowchart_sequence_and_unicode() {
        for source in [
            "flowchart LR\n A[开始] --> B{是否完成}\n B -->|是| C[结束]",
            "sequenceDiagram\n participant A as 客户端\n participant B as 服务端\n A->>B: 请求\n B-->>A: 响应",
            "classDiagram\n Animal <|-- Duck",
            "stateDiagram-v2\n [*] --> Ready\n Ready --> [*]",
        ] {
            let rendered = render_mermaid(source, ThemePreset::Sage).unwrap();
            assert!(rendered.svg.contains("<svg"));
            assert!(rendered.width > 0. && rendered.height > 0.);
        }
    }

    #[test]
    fn dark_presets_render_dark_surfaces_and_light_labels() {
        for theme in ThemePreset::ALL.into_iter().filter(|theme| theme.is_dark()) {
            let rendered = render_mermaid("flowchart LR\n A[Start] --> B[Done]", theme).unwrap();
            let p = theme.palette();
            assert!(rendered.svg.contains(&format!("#{:06x}", p.surface)));
            assert!(rendered.svg.contains(&format!("#{:06x}", p.text)));
            assert!(rendered.svg.contains(&format!("#{:06x}", p.accent_tint)));
            assert!(rendered.width > 0. && rendered.height > 0.);
        }
    }

    #[test]
    fn invalid_input_reports_errors_and_limits() {
        assert!(render_mermaid("not_a_diagram", ThemePreset::Sage).is_err());
        assert!(render_mermaid(&"A".repeat(256 * 1024 + 1), ThemePreset::Sage).is_err());
    }
    #[test]
    fn png_export_preserves_dimensions_and_rgba_colors() {
        let rendered = rasterize(MermaidSvg {
            svg: "<svg xmlns='http://www.w3.org/2000/svg' width='2' height='1'><rect width='1' height='1' fill='#ff0000'/><rect x='1' width='1' height='1' fill='#0000ff'/></svg>".into(),
            width: 2., height: 1.,
        }).unwrap();
        assert!(rendered.png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let png = resvg::tiny_skia::Pixmap::decode_png(&rendered.png).unwrap();
        assert_eq!((png.width(), png.height()), (4, 2));
        assert_eq!(&png.data()[..4], &[255, 0, 0, 255]);
        assert_eq!(&png.data()[12..16], &[0, 0, 255, 255]);
        assert_eq!(&rendered.image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    }
    #[test]
    fn native_raster_keeps_text_and_color_channels() {
        let svg = render_mermaid("flowchart LR\n A[开始] --> B[结束]", ThemePreset::Sage).unwrap();
        let image = rasterize(svg).unwrap();
        assert!(image.image.size(0).width.0 > 0);
        assert!(
            image
                .image
                .as_bytes(0)
                .unwrap()
                .chunks_exact(4)
                .any(|p| p[3] > 0 && p[0] != p[2])
        );
    }

    #[test]
    fn dynamic_raster_scale_respects_hi_dpi_and_caps() {
        let svg = MermaidSvg {
            svg: "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='200'><rect width='100' height='200' fill='#336699'/></svg>".into(),
            width: 100.,
            height: 200.,
        };
        let (img_hi, scale_hi, png_opt) = rasterize_pixmap(&svg, 4.0, false).unwrap();
        assert!(png_opt.is_none());
        assert!((scale_hi - 4.0).abs() < 0.01);
        assert_eq!((img_hi.size(0).width.0, img_hi.size(0).height.0), (400, 800));

        // Very large diagram stays within pixel and side caps.
        let capped = clamp_raster_scale(4000., 8000., 6.0);
        assert!(4000. * capped <= MAX_RASTER_SIDE + 1.0);
        assert!(8000. * capped <= MAX_RASTER_SIDE + 1.0);
        assert!((4000. * capped) * (8000. * capped) <= MAX_RASTER_PIXELS + 1000.0);
    }

    #[test]
    fn viewport_fit_width_keeps_tall_diagrams_readable_from_top() {
        let vp = ViewportState::default();
        // Tall sequence diagram: 600x2400 inside 760x480 card.
        let resolved = vp.resolve(600., 2400., 760., 480., 1.0);
        assert!((resolved.scale - 1.0).abs() < 0.001);
        assert!((resolved.offset_y - 0.0).abs() < 0.001);
        assert!(resolved.overflows);

        // FitContain shrinks the whole diagram into 480px height.
        let mut contain = vp;
        contain.set_mode(FitMode::FitContain);
        let contained = contain.resolve(600., 2400., 760., 480., 1.0);
        assert!((contained.scale - 0.2).abs() < 0.001);
        assert!(!contained.overflows);

        // Zooming preserves manual scale and stays clamped.
        let mut zoomed = vp;
        zoomed.zoom_to(2.0, 600., 2400., 760., 480., 1.0);
        assert_eq!(zoomed.mode, FitMode::Manual(2.0));
    }

    #[test]
    fn sequence_rect_highlights_participants_and_message_labels() {
        let source = "\
sequenceDiagram
    participant Client as 客户端
    participant Handler as HTTP Handler<br/>(api/long_handler_name)
    rect rgb(240, 248, 255)
        Note over Client,Handler: 1. 请求阶段
        Client->>Handler: POST /api/items/batch_create_with_long_path
        alt 校验失败
            Handler-->>Client: 返回错误
        end
    end";
        let rendered = render_mermaid(source, ThemePreset::Sage).unwrap();
        assert!(rendered.svg.contains("sequence-rect-highlights"));
        assert!(rendered.svg.contains("fill=\"rgb(240, 248, 255)\""));
        assert!(!rendered.svg.contains("[rgb(240, 248, 255)]"));
        // Normal alt frames remain intact.
        assert!(rendered.svg.contains("alt"));
        assert!(rendered.svg.contains("[校验失败]"));

        // Ensure SVG rasterizes cleanly with resvg.
        let image = rasterize(rendered).unwrap();
        assert!(image.image.size(0).width.0 > 0);
    }

    #[test]
    fn sequence_single_participant_alt_expands_and_rects_do_not_overlap() {
        let source = "\
sequenceDiagram
    participant Client as 客户端
    participant Handler as HTTP Handler
    rect rgb(240, 248, 255)
        Note over Client,Handler: 1. 第一阶段
        Client->>Handler: 发起请求
        Handler->>Handler: 校验参数
        alt 特殊场景处理
            Handler->>Handler: 过滤无效项
        end
    end
    rect rgb(255, 250, 240)
        Note over Client,Handler: 2. 第二阶段
        Handler-->>Client: 返回响应
    end";
        let parsed = parse_mermaid_strict(source).unwrap();
        let mut options = RenderOptions::default();
        let (layout, highlights) = layout_mermaid(
            &parsed.graph,
            &options.theme,
            &mut options.layout,
            false,
        );
        assert_eq!(highlights.len(), 2);
        assert!(
            highlights[1].y >= highlights[0].y + highlights[0].height,
            "adjacent rect highlights should not overlap: {:?}",
            highlights
        );
        let mermaid_rs_renderer::layout::DiagramData::Sequence(seq) = &layout.diagram else {
            panic!("expected sequence diagram");
        };
        assert_eq!(seq.frames.len(), 1);
        let alt = &seq.frames[0];
        // Single-participant alt frame must be widened past its pentagon + condition label.
        assert!(
            alt.width > alt.label_box.2 + 80.0,
            "alt frame too narrow: width={}, label_box={:?}",
            alt.width,
            alt.label_box
        );
        assert!(
            alt.section_labels[0].x > alt.label_box.0 + alt.label_box.2,
            "alt condition label overlaps pentagon: label={:?}, box={:?}",
            alt.section_labels[0].x,
            alt.label_box
        );
    }
}
