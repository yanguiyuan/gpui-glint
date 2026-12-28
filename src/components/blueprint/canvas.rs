use super::*;
use gpui::{
    Bounds, IntoElement, ParentElement, PathBuilder, Pixels, Point, Styled, Window, canvas, point,
    px, rgb, rgba,
};

fn color_alpha(hex: u32, alpha: u8) -> gpui::Rgba {
    rgba((hex << 8) | u32::from(alpha))
}

#[derive(Clone)]
struct WirePaintItem {
    from: (f32, f32),
    to: (f32, f32),
    color: u32,
    is_exec: bool,
    selected: bool,
    hovered: bool,
    active: bool,
}

pub(super) fn render_backdrop_and_wires(graph: &BlueprintGraph, theme: ThemePreset) -> impl IntoElement {
    let dark = theme.is_dark();
    let p = theme.palette();
    let bg_color = if dark { 0x161920 } else { p.workspace };
    let minor_grid = if dark {
        color_alpha(0xffffff, 0x0b)
    } else {
        color_alpha(0x0f172a, 0x0c)
    };
    let major_grid = if dark {
        color_alpha(0xffffff, 0x18)
    } else {
        color_alpha(0x0f172a, 0x18)
    };

    let pan = graph.pan;
    let zoom = graph.zoom;
    let bounds_slot = graph.viewport_bounds.clone();

    let mut wires = Vec::with_capacity(graph.data.edges.len());
    for edge in &graph.data.edges {
        let Some(from_node) = graph.data.nodes.iter().find(|n| n.id == edge.from_node) else {
            continue;
        };
        let Some(to_node) = graph.data.nodes.iter().find(|n| n.id == edge.to_node) else {
            continue;
        };
        let Some(out_pin) = from_node.outputs.iter().find(|p| p.id == edge.from_pin) else {
            continue;
        };
        let (Some(fw), Some(tw)) = (
            pin_world_position(from_node, &edge.from_pin, PinDirection::Output),
            pin_world_position(to_node, &edge.to_pin, PinDirection::Input),
        ) else {
            continue;
        };
        wires.push(WirePaintItem {
            from: world_to_screen(fw, pan, zoom),
            to: world_to_screen(tw, pan, zoom),
            color: out_pin.kind.color(dark),
            is_exec: out_pin.kind == PinKind::Exec,
            selected: graph.selected_edge.as_deref() == Some(edge.id.as_str()),
            hovered: graph.hovered_edge.as_deref() == Some(edge.id.as_str()),
            active: edge.active,
        });
    }

    let preview_wire = match &graph.drag_mode {
        Some(DragMode::ConnectWire {
            anchor_dir,
            anchor_world,
            cursor_local,
            kind,
            snap_target,
            ..
        }) => {
            let anchor_screen = world_to_screen(*anchor_world, pan, zoom);
            let target_screen = snap_target
                .as_ref()
                .map(|(_, _, _, w)| world_to_screen(*w, pan, zoom))
                .unwrap_or(*cursor_local);
            let (from, to) = match anchor_dir {
                PinDirection::Output => (anchor_screen, target_screen),
                PinDirection::Input => (target_screen, anchor_screen),
            };
            Some((from, to, kind.color(dark), snap_target.is_some()))
        }
        _ => None,
    };

    canvas(
        move |bounds: Bounds<Pixels>, _, _| {
            bounds_slot.set(bounds);
            bounds
        },
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);

            // Base UE-like slate canvas background.
            window.paint_quad(gpui::fill(bounds, rgb(bg_color)));

            // Minor & major grid lines.
            let major_step = 120.0 * zoom;
            let minor_step = 24.0 * zoom;

            if zoom >= 0.65 && minor_step >= 10.0 {
                let mut minor = PathBuilder::stroke(px(1.0));
                let start_x = pan.0.rem_euclid(minor_step);
                let mut x = start_x;
                while x < w {
                    minor.move_to(point(px(ox + x), px(oy)));
                    minor.line_to(point(px(ox + x), px(oy + h)));
                    x += minor_step;
                }
                let start_y = pan.1.rem_euclid(minor_step);
                let mut y = start_y;
                while y < h {
                    minor.move_to(point(px(ox), px(oy + y)));
                    minor.line_to(point(px(ox + w), px(oy + y)));
                    y += minor_step;
                }
                if let Ok(path) = minor.build() {
                    window.paint_path(path, minor_grid);
                }
            }

            if major_step >= 20.0 {
                let mut major = PathBuilder::stroke(px(1.0));
                let start_x = pan.0.rem_euclid(major_step);
                let mut x = start_x;
                while x < w {
                    major.move_to(point(px(ox + x), px(oy)));
                    major.line_to(point(px(ox + x), px(oy + h)));
                    x += major_step;
                }
                let start_y = pan.1.rem_euclid(major_step);
                let mut y = start_y;
                while y < h {
                    major.move_to(point(px(ox), px(oy + y)));
                    major.line_to(point(px(ox + w), px(oy + y)));
                    y += major_step;
                }
                if let Ok(path) = major.build() {
                    window.paint_path(path, major_grid);
                }
            }

            // Paint edges (glow/shadow underpass + crisp core stroke).
            let scale = zoom.clamp(0.75, 1.30);
            for wire in &wires {
                let (p0, c1, c2, p3) = bezier_points(wire.from, wire.to, zoom);
                let to_win = |pt: Point<Pixels>| point(pt.x + bounds.origin.x, pt.y + bounds.origin.y);
                let (wp0, wc1, wc2, wp3) = (to_win(p0), to_win(c1), to_win(c2), to_win(p3));
                let core_width = if wire.is_exec { 2.6 * scale } else { 2.0 * scale };
                let extra = if wire.selected {
                    1.6
                } else if wire.hovered {
                    0.8
                } else {
                    0.0
                };

                if wire.active || wire.selected || wire.hovered {
                    let glow_color = if wire.selected {
                        p.accent
                    } else if wire.active {
                        0x38bdf8
                    } else {
                        wire.color
                    };
                    let mut glow = PathBuilder::stroke(px(core_width + 4.5 + extra));
                    glow.move_to(wp0);
                    glow.cubic_bezier_to(wp3, wc1, wc2);
                    if let Ok(path) = glow.build() {
                        window.paint_path(path, color_alpha(glow_color, if wire.selected { 0x66 } else { 0x3b }));
                    }
                } else {
                    let mut shadow = PathBuilder::stroke(px(core_width + 2.0));
                    shadow.move_to(wp0);
                    shadow.cubic_bezier_to(wp3, wc1, wc2);
                    if let Ok(path) = shadow.build() {
                        window.paint_path(path, color_alpha(0x000000, if dark { 0x55 } else { 0x16 }));
                    }
                }

                let mut core = PathBuilder::stroke(px(core_width + extra));
                core.move_to(wp0);
                core.cubic_bezier_to(wp3, wc1, wc2);
                if let Ok(path) = core.build() {
                    let stroke_color = if wire.selected {
                        p.accent
                    } else if wire.active {
                        0x7dd3fc
                    } else {
                        wire.color
                    };
                    window.paint_path(path, rgb(stroke_color));
                }
            }

            // Paint in-progress wire drag preview.
            if let Some((from, to, color, snapped)) = preview_wire {
                let (p0, c1, c2, p3) = bezier_points(from, to, zoom);
                let to_win = |pt: Point<Pixels>| point(pt.x + bounds.origin.x, pt.y + bounds.origin.y);
                let (wp0, wc1, wc2, wp3) = (to_win(p0), to_win(c1), to_win(c2), to_win(p3));
                let mut preview = PathBuilder::stroke(px(if snapped { 2.8 } else { 2.2 }));
                if !snapped {
                    preview = preview.dash_array(&[px(6.0), px(4.0)]);
                }
                preview.move_to(wp0);
                preview.cubic_bezier_to(wp3, wc1, wc2);
                if let Ok(path) = preview.build() {
                    window.paint_path(path, color_alpha(color, if snapped { 0xff } else { 0xd0 }));
                }
            }
        },
    )
    .size_full()
}

/// Draws the classic UE Blueprint pin glyph: pentagon arrow for `Exec`, circle for data.
pub(super) fn render_pin_glyph(
    kind: PinKind,
    connected: bool,
    highlighted: bool,
    dark: bool,
    size_px: f32,
) -> impl IntoElement {
    let color = kind.color(dark);
    let fill_color = color_alpha(color, if connected || highlighted { 0xff } else { 0x00 });
    let stroke_color = rgb(if highlighted { 0xffffff } else { color });
    let is_exec = kind == PinKind::Exec;

    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let s = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
            let cx = ox + s * 0.5;
            let cy = oy + s * 0.5;

            if is_exec {
                let half_w = s * 0.36;
                let half_h = s * 0.36;
                let pts = [
                    point(px(cx - half_w), px(cy - half_h)),
                    point(px(cx + half_w * 0.25), px(cy - half_h)),
                    point(px(cx + half_w * 1.15), px(cy)),
                    point(px(cx + half_w * 0.25), px(cy + half_h)),
                    point(px(cx - half_w), px(cy + half_h)),
                ];
                if connected || highlighted {
                    let mut fill = PathBuilder::fill();
                    fill.add_polygon(&pts, true);
                    if let Ok(path) = fill.build() {
                        window.paint_path(path, fill_color);
                    }
                }
                let mut stroke = PathBuilder::stroke(px(1.5));
                stroke.add_polygon(&pts, true);
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, stroke_color);
                }
            } else {
                let r = s * 0.32;
                let segs = 16usize;
                let pts: Vec<Point<Pixels>> = (0..segs)
                    .map(|i| {
                        let angle = std::f32::consts::TAU * (i as f32 / segs as f32);
                        point(px(cx + angle.cos() * r), px(cy + angle.sin() * r))
                    })
                    .collect();
                if connected || highlighted {
                    let mut fill = PathBuilder::fill();
                    fill.add_polygon(&pts, true);
                    if let Ok(path) = fill.build() {
                        window.paint_path(path, fill_color);
                    }
                }
                let mut stroke = PathBuilder::stroke(px(1.6));
                stroke.add_polygon(&pts, true);
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, stroke_color);
                }
            }
        },
    )
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink_0()
}

pub(super) fn render_minimap(graph: &BlueprintGraph, theme: ThemePreset) -> impl IntoElement {
    let dark = theme.is_dark();
    let p = theme.palette();
    let nodes: Vec<((f32, f32), (f32, f32), u32)> = graph
        .data
        .nodes
        .iter()
        .map(|n| (n.position, (n.width, node_height(n)), n.tone.header_color()))
        .collect();
    let pan = graph.pan;
    let zoom = graph.zoom;
    let vp_bounds = graph.viewport_bounds.get();
    let vp_w = f32::from(vp_bounds.size.width).max(1.0);
    let vp_h = f32::from(vp_bounds.size.height).max(1.0);

    let bg = color_alpha(if dark { 0x0f1218 } else { p.surface }, 0xdc);
    let border = rgb(p.border);
    let vp_stroke = rgb(p.accent);

    gpui::div()
        .w(px(148.0))
        .h(px(92.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
                    if nodes.is_empty() {
                        return;
                    }
                    let mut min_x = f32::INFINITY;
                    let mut min_y = f32::INFINITY;
                    let mut max_x = f32::NEG_INFINITY;
                    let mut max_y = f32::NEG_INFINITY;
                    for ((x, y), (w, h), _) in &nodes {
                        min_x = min_x.min(*x);
                        min_y = min_y.min(*y);
                        max_x = max_x.max(*x + *w);
                        max_y = max_y.max(*y + *h);
                    }
                    let vw_world = vp_w / zoom;
                    let vh_world = vp_h / zoom;
                    let vx0 = -pan.0 / zoom;
                    let vy0 = -pan.1 / zoom;
                    min_x = min_x.min(vx0);
                    min_y = min_y.min(vy0);
                    max_x = max_x.max(vx0 + vw_world);
                    max_y = max_y.max(vy0 + vh_world);

                    let pad = 8.0;
                    let bw = (f32::from(bounds.size.width) - pad * 2.0).max(1.0);
                    let bh = (f32::from(bounds.size.height) - pad * 2.0).max(1.0);
                    let span_x = (max_x - min_x).max(100.0);
                    let span_y = (max_y - min_y).max(60.0);
                    let scale = (bw / span_x).min(bh / span_y);
                    let ox = f32::from(bounds.origin.x) + pad + (bw - span_x * scale) * 0.5;
                    let oy = f32::from(bounds.origin.y) + pad + (bh - span_y * scale) * 0.5;

                    for ((x, y), (w, h), color) in &nodes {
                        let rect = Bounds::new(
                            point(px(ox + (*x - min_x) * scale), px(oy + (*y - min_y) * scale)),
                            gpui::size(px((*w * scale).max(6.0)), px((*h * scale).max(4.0))),
                        );
                        window.paint_quad(gpui::fill(rect, color_alpha(*color, 0xcc)));
                    }

                    let vx = ox + (vx0 - min_x) * scale;
                    let vy = oy + (vy0 - min_y) * scale;
                    let vw = vw_world * scale;
                    let vh = vh_world * scale;
                    let mut frame = PathBuilder::stroke(px(1.2));
                    frame.add_polygon(
                        &[
                            point(px(vx), px(vy)),
                            point(px(vx + vw), px(vy)),
                            point(px(vx + vw), px(vy + vh)),
                            point(px(vx), px(vy + vh)),
                        ],
                        true,
                    );
                    if let Ok(path) = frame.build() {
                        window.paint_path(path, vp_stroke);
                    }
                },
            )
            .size_full(),
        )
}
