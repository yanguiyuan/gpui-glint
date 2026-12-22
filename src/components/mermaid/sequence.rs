use std::collections::HashMap;

use mermaid_rs_renderer::ir::{SequenceFrame, SequenceFrameKind};
use mermaid_rs_renderer::layout::{DiagramData, EdgeLayout, SequenceNoteLayout, TextBlock};
use mermaid_rs_renderer::{DiagramKind, Graph, Layout, Theme};

/// Background highlight rectangle extracted from `sequenceDiagram` `rect <color> ... end` blocks.
#[derive(Clone, Debug)]
pub(super) struct RectHighlight {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub fill: String,
    pub opacity: f32,
}

/// Post-process sequence diagram layouts to fix renderer gaps:
/// 1. Widen participant boxes (and lane spacing) so long labels never overflow their borders.
/// 2. Pull runaway horizontal message labels back above their arrows instead of outside the chart.
/// 3. Expand narrow single-participant frames (`alt`/`opt`/`loop`), insert vertical clearance
///    above frame headers so they never collide with preceding messages/notes, and convert
///    `rect <color>` blocks into clean background highlight rects.
pub(super) fn polish(
    layout: &mut Layout,
    graph: &Graph,
    theme: &Theme,
    is_dark: bool,
) -> Vec<RectHighlight> {
    if layout.kind != DiagramKind::Sequence {
        return Vec::new();
    }
    widen_participants_and_lanes(layout, theme);
    recenter_runaway_message_labels(layout);
    polish_frames_and_extract_rects(layout, graph, theme, is_dark)
}

/// Insert `rect <color>` highlight rectangles directly after the SVG's root background `<rect/>`
/// so they sit behind lifelines, frames, notes, and messages.
pub(super) fn inject_rect_highlights(svg: String, highlights: &[RectHighlight]) -> String {
    if highlights.is_empty() {
        return svg;
    }
    let Some(rect_start) = svg.find("<rect ") else {
        return svg;
    };
    let Some(rel_end) = svg[rect_start..].find("/>") else {
        return svg;
    };
    let insert_pos = rect_start + rel_end + 2;
    let mut layer = String::from("<g class=\"sequence-rect-highlights\">");
    for rect in highlights {
        layer.push_str(&format!(
            "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{}\" fill-opacity=\"{:.2}\" rx=\"4\" ry=\"4\"/>",
            rect.x, rect.y, rect.width, rect.height, rect.fill, rect.opacity
        ));
    }
    layer.push_str("</g>");
    let mut out = String::with_capacity(svg.len() + layer.len());
    out.push_str(&svg[..insert_pos]);
    out.push_str(&layer);
    out.push_str(&svg[insert_pos..]);
    out
}

fn estimate_text_block_width(block: &TextBlock, font_size: f32) -> f32 {
    let font = font_size.max(14.0);
    let max_line = block
        .lines
        .iter()
        .map(|line| {
            line.chars()
                .map(|ch| {
                    if ch.is_ascii_whitespace() {
                        font * 0.34
                    } else if ch.is_ascii_uppercase() {
                        font * 0.68
                    } else if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
                        font * 0.56
                    } else if ch.is_ascii_punctuation() {
                        font * 0.42
                    } else {
                        // CJK and other wide Unicode glyphs
                        font * 1.02
                    }
                })
                .sum::<f32>()
        })
        .fold(0.0_f32, f32::max);
    max_line.max(block.width)
}

fn widen_participants_and_lanes(layout: &mut Layout, theme: &Theme) {
    let mut lanes: Vec<(String, f32, f32, f32)> = layout
        .nodes
        .values()
        .map(|node| {
            let old_center = node.x + node.width * 0.5;
            let needed = estimate_text_block_width(&node.label, theme.font_size) + 28.0;
            let target_w = node.width.max(needed).ceil();
            (node.id.clone(), old_center, node.width, target_w)
        })
        .collect();
    if lanes.is_empty() {
        return;
    }
    lanes.sort_by(|a, b| a.1.total_cmp(&b.1));

    let any_widened = lanes.iter().any(|(_, _, old_w, new_w)| *new_w > *old_w + 0.5);
    if !any_widened {
        return;
    }

    let min_gap = (theme.font_size * 2.4).max(36.0);
    let mut shifts = vec![0.0_f32; lanes.len()];
    // Keep the leftmost participant's left edge >= 0.
    let first_left = lanes[0].1 - lanes[0].3 * 0.5;
    if first_left < 0.0 {
        shifts[0] = -first_left;
    }
    for i in 1..lanes.len() {
        let prev_new_center = lanes[i - 1].1 + shifts[i - 1];
        let required_center = prev_new_center + (lanes[i - 1].3 + lanes[i].3) * 0.5 + min_gap;
        let current_center = lanes[i].1 + shifts[i - 1];
        let extra = (required_center - current_center).max(0.0);
        shifts[i] = shifts[i - 1] + extra;
    }

    let old_centers: Vec<f32> = lanes.iter().map(|l| l.1).collect();
    let map_x = |x: f32| -> f32 {
        if old_centers.len() == 1 || x <= old_centers[0] {
            return x + shifts[0];
        }
        let last = old_centers.len() - 1;
        if x >= old_centers[last] {
            return x + shifts[last];
        }
        for i in 0..last {
            let a = old_centers[i];
            let b = old_centers[i + 1];
            if x >= a && x <= b {
                let t = if (b - a).abs() > 0.001 {
                    (x - a) / (b - a)
                } else {
                    0.0
                };
                return x + shifts[i] + (shifts[i + 1] - shifts[i]) * t;
            }
        }
        x + shifts[last]
    };

    let target_by_id: HashMap<&str, (f32, f32)> = lanes
        .iter()
        .enumerate()
        .map(|(i, (id, old_c, _, new_w))| (id.as_str(), (old_c + shifts[i], *new_w)))
        .collect();

    for node in layout.nodes.values_mut() {
        if let Some(&(new_center, new_w)) = target_by_id.get(node.id.as_str()) {
            node.width = new_w;
            node.x = new_center - new_w * 0.5;
        }
    }

    for edge in &mut layout.edges {
        for pt in &mut edge.points {
            pt.0 = map_x(pt.0);
        }
        if let Some(anchor) = &mut edge.label_anchor {
            anchor.0 = map_x(anchor.0);
        }
        if let Some(anchor) = &mut edge.start_label_anchor {
            anchor.0 = map_x(anchor.0);
        }
        if let Some(anchor) = &mut edge.end_label_anchor {
            anchor.0 = map_x(anchor.0);
        }
    }

    if let DiagramData::Sequence(seq) = &mut layout.diagram {
        for lifeline in &mut seq.lifelines {
            lifeline.x = map_x(lifeline.x);
        }
        for foot in &mut seq.footboxes {
            if let Some(&(new_center, new_w)) = target_by_id.get(foot.id.as_str()) {
                foot.width = new_w;
                foot.x = new_center - new_w * 0.5;
            }
        }
        for act in &mut seq.activations {
            let center = map_x(act.x + act.width * 0.5);
            act.x = center - act.width * 0.5;
        }
        for num in &mut seq.numbers {
            num.x = map_x(num.x);
        }
        for note in &mut seq.notes {
            let left = map_x(note.x);
            let right = map_x(note.x + note.width);
            let span = (right - left).max(note.width);
            let mid = (left + right) * 0.5;
            note.width = span;
            note.x = mid - span * 0.5;
        }
        for seq_box in &mut seq.boxes {
            let left = map_x(seq_box.x);
            let right = map_x(seq_box.x + seq_box.width);
            seq_box.x = left;
            seq_box.width = (right - left).max(seq_box.width);
        }
        for frame in &mut seq.frames {
            let old_x = frame.x;
            let left = map_x(frame.x);
            let right = map_x(frame.x + frame.width);
            let dx_left = left - old_x;
            frame.x = left;
            frame.width = (right - left).max(frame.width);
            frame.label_box.0 += dx_left;
            frame.label.x += dx_left;
            for label in &mut frame.section_labels {
                label.x = map_x(label.x);
            }
        }
    }

    let max_right = layout
        .nodes
        .values()
        .map(|n| n.x + n.width)
        .fold(0.0_f32, f32::max);
    layout.width = map_x(layout.width).max(max_right);
}

fn recenter_runaway_message_labels(layout: &mut Layout) {
    for edge in &mut layout.edges {
        let Some(label) = &edge.label else {
            continue;
        };
        if edge.points.len() != 2 {
            continue;
        }
        let (x1, y1) = edge.points[0];
        let (x2, y2) = edge.points[1];
        if (x1 - x2).abs() <= 1.0 || (y1 - y2).abs() > 1.0 {
            continue;
        }
        let x_min = x1.min(x2);
        let x_max = x1.max(x2);
        let mid_x = (x_min + x_max) * 0.5;
        let runaway = match edge.label_anchor {
            None => true,
            Some((ax, ay)) => ax < x_min || ax > x_max || (ay - y1).abs() > label.height + 26.0,
        };
        if runaway {
            edge.label_anchor = Some((mid_x, y1 - label.height * 0.5 - 6.0));
        }
    }
}

fn edge_bounds(edge: &EdgeLayout, font_size: f32) -> Option<(f32, f32, f32, f32)> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &(x, y) in &edge.points {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    if let (Some(label), Some((ax, ay))) = (&edge.label, edge.label_anchor) {
        let w = estimate_text_block_width(label, font_size);
        let h = label.height.max(font_size);
        min_x = min_x.min(ax - w * 0.5);
        max_x = max_x.max(ax + w * 0.5);
        min_y = min_y.min(ay - h * 0.5);
        max_y = max_y.max(ay + h * 0.5);
    }
    if min_x.is_finite() && min_y.is_finite() {
        Some((min_x, max_x, min_y, max_y))
    } else {
        None
    }
}

fn range_content_bounds(
    edges: &[EdgeLayout],
    notes: &[SequenceNoteLayout],
    start_idx: usize,
    end_idx: usize,
    font_size: f32,
) -> Option<(f32, f32, f32, f32)> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let clamped_end = end_idx.min(edges.len());
    for edge in &edges[start_idx.min(clamped_end)..clamped_end] {
        if let Some((ex0, ex1, ey0, ey1)) = edge_bounds(edge, font_size) {
            min_x = min_x.min(ex0);
            max_x = max_x.max(ex1);
            min_y = min_y.min(ey0);
            max_y = max_y.max(ey1);
        }
    }
    // Use strict `< end_idx` so a Note belonging to the *next* block at `note.index == end_idx`
    // is not pulled into the previous frame or rect highlight.
    for note in notes {
        if note.index >= start_idx && note.index < end_idx {
            min_x = min_x.min(note.x);
            max_x = max_x.max(note.x + note.width);
            min_y = min_y.min(note.y);
            max_y = max_y.max(note.y + note.height);
        }
    }
    if min_x.is_finite() && min_y.is_finite() {
        Some((min_x, max_x, min_y, max_y))
    } else {
        None
    }
}

fn shift_below_index(layout: &mut Layout, from_idx: usize, split_y: f32, dy: f32) {
    if dy <= 0.01 {
        return;
    }
    for edge in layout.edges.iter_mut().skip(from_idx) {
        for pt in &mut edge.points {
            pt.1 += dy;
        }
        if let Some(anchor) = &mut edge.label_anchor {
            anchor.1 += dy;
        }
        if let Some(anchor) = &mut edge.start_label_anchor {
            anchor.1 += dy;
        }
        if let Some(anchor) = &mut edge.end_label_anchor {
            anchor.1 += dy;
        }
    }
    if let DiagramData::Sequence(seq) = &mut layout.diagram {
        for note in &mut seq.notes {
            if note.index >= from_idx {
                note.y += dy;
            }
        }
        for num in seq.numbers.iter_mut().skip(from_idx) {
            num.y += dy;
        }
        for act in &mut seq.activations {
            if act.y >= split_y - 2.0 {
                act.y += dy;
            } else if act.y + act.height >= split_y - 2.0 {
                act.height += dy;
            }
        }
        for lifeline in &mut seq.lifelines {
            lifeline.y2 += dy;
        }
        for foot in &mut seq.footboxes {
            foot.y += dy;
        }
        for seq_box in &mut seq.boxes {
            seq_box.height += dy;
        }
    }
    layout.height += dy;
}

fn sorted_source_frames(graph: &Graph, edge_count: usize) -> Vec<SequenceFrame> {
    let mut frames = graph.sequence_frames.clone();
    frames.sort_by(|a, b| {
        a.start_idx
            .cmp(&b.start_idx)
            .then_with(|| b.end_idx.cmp(&a.end_idx))
    });
    frames.retain(|f| f.start_idx < f.end_idx && f.start_idx < edge_count);
    frames
}

fn polish_frames_and_extract_rects(
    layout: &mut Layout,
    graph: &Graph,
    theme: &Theme,
    is_dark: bool,
) -> Vec<RectHighlight> {
    let source_frames = sorted_source_frames(graph, layout.edges.len());
    let lifeline_start = match &layout.diagram {
        DiagramData::Sequence(seq) => seq.lifelines.first().map(|l| l.y1).unwrap_or(65.0),
        _ => return Vec::new(),
    };

    // Pass 1: insert vertical breathing room before non-Rect frame headers (`alt`/`opt`/`loop`)
    // when they would otherwise collide with the message/note directly above them.
    let frame_count = match &layout.diagram {
        DiagramData::Sequence(seq) => seq.frames.len(),
        _ => 0,
    };
    let has_exact_map = source_frames.len() == frame_count;

    if has_exact_map {
        for (idx, src) in source_frames.iter().enumerate() {
            if src.kind == SequenceFrameKind::Rect {
                continue;
            }
            let label_box_h = match &layout.diagram {
                DiagramData::Sequence(seq) => seq.frames[idx].label_box.3,
                _ => 20.0,
            };
            let header_pad = label_box_h + 12.0;
            let (content_min_y, prev_bottom) = match &layout.diagram {
                DiagramData::Sequence(seq) => {
                    let Some((_, _, c_min_y, _)) = range_content_bounds(
                        &layout.edges,
                        &seq.notes,
                        src.start_idx,
                        src.end_idx,
                        theme.font_size,
                    ) else {
                        continue;
                    };
                    let mut prev_b = lifeline_start + 4.0;
                    if src.start_idx > 0 {
                        if let Some((_, _, _, ey1)) =
                            edge_bounds(&layout.edges[src.start_idx - 1], theme.font_size)
                        {
                            prev_b = prev_b.max(ey1);
                        }
                        for note in &seq.notes {
                            if note.index < src.start_idx {
                                prev_b = prev_b.max(note.y + note.height);
                            }
                        }
                    }
                    (c_min_y, prev_b)
                }
                _ => continue,
            };
            let desired_top = content_min_y - header_pad;
            let min_allowed_top = prev_bottom + 10.0;
            if desired_top < min_allowed_top {
                let dy = min_allowed_top - desired_top;
                shift_below_index(layout, src.start_idx, content_min_y, dy);
            }
        }
    }

    // Pass 2: recompute tight horizontal & vertical bounds for every frame, widen narrow
    // single-participant frames, place section labels cleanly beside the pentagon badge,
    // and split `Rect` blocks into background `RectHighlight`s.
    let DiagramData::Sequence(seq) = &mut layout.diagram else {
        return Vec::new();
    };
    let lifeline_end = seq
        .lifelines
        .first()
        .map(|l| l.y2)
        .unwrap_or(layout.height);

    // First compute updated non-Rect frames so enclosing `Rect` highlights can wrap them cleanly.
    let mut kept_frames = Vec::new();
    let mut kept_ranges: Vec<(usize, usize, f32, f32, f32, f32)> = Vec::new();
    let mut raw_rects: Vec<(Option<(usize, usize)>, mermaid_rs_renderer::layout::SequenceFrameLayout)> =
        Vec::new();

    for (idx, mut frame) in std::mem::take(&mut seq.frames).into_iter().enumerate() {
        let range = has_exact_map.then(|| (source_frames[idx].start_idx, source_frames[idx].end_idx));
        if frame.kind == SequenceFrameKind::Rect {
            raw_rects.push((range, frame));
            continue;
        }

        if let Some((start_idx, end_idx)) = range
            && let Some((c_min_x, c_max_x, c_min_y, c_max_y)) = range_content_bounds(
                &layout.edges,
                &seq.notes,
                start_idx,
                end_idx,
                theme.font_size,
            )
        {
            let header_pad = frame.label_box.3 + 12.0;
            let new_y = (c_min_y - header_pad).max(lifeline_start + 6.0);
            let new_bottom = (c_max_y + 12.0).min(lifeline_end - 4.0);
            frame.y = new_y;
            frame.height = (new_bottom - new_y).max(frame.label_box.3 + 20.0);
            frame.label_box.1 = new_y;
            frame.label.y = new_y + frame.label_box.3 * 0.5;

            let cond_w = frame
                .section_labels
                .first()
                .map(|l| estimate_text_block_width(&l.text, theme.font_size))
                .unwrap_or(0.0);
            let header_min_w = if cond_w > 0.0 {
                frame.label_box.2 + 12.0 + cond_w + 16.0
            } else {
                frame.label_box.2 + 24.0
            };

            let new_x = frame.x.min(c_min_x - 12.0).max(4.0);
            let new_right = (frame.x + frame.width)
                .max(c_max_x + 14.0)
                .max(new_x + header_min_w);
            frame.x = new_x;
            frame.width = new_right - new_x;
            frame.label_box.0 = new_x;
            frame.label.x = new_x + frame.label_box.2 * 0.5;
            if let Some(first_sec) = frame.section_labels.first_mut() {
                first_sec.x = frame.label_box.0 + frame.label_box.2 + 12.0 + cond_w * 0.5;
                first_sec.y = new_y + frame.label_box.3 * 0.5;
            }

            // Re-align section dividers (`else` / `and` / `option`) after any vertical shifts.
            let sections = &source_frames[idx].sections;
            if sections.len() > 1 {
                let mut new_dividers = Vec::with_capacity(sections.len() - 1);
                for pair in sections.windows(2) {
                    let prev_end = pair[0].end_idx;
                    let upper_y = prev_end
                        .checked_sub(1)
                        .and_then(|i| layout.edges.get(i))
                        .and_then(|e| edge_bounds(e, theme.font_size))
                        .map(|(_, _, _, y1)| y1)
                        .unwrap_or(new_y + frame.label_box.3);
                    let lower_y = layout
                        .edges
                        .get(prev_end)
                        .and_then(|e| edge_bounds(e, theme.font_size))
                        .map(|(_, _, y0, _)| y0)
                        .unwrap_or(upper_y + 18.0);
                    let div_y = if lower_y > upper_y + 4.0 {
                        (upper_y + lower_y) * 0.5
                    } else {
                        upper_y + 10.0
                    };
                    new_dividers.push(div_y);
                }
                for (sec_idx, sec_label) in frame.section_labels.iter_mut().enumerate().skip(1) {
                    if let Some(&div_y) = new_dividers.get(sec_idx - 1) {
                        sec_label.y = div_y + theme.font_size * 0.85;
                    }
                    sec_label.x = frame.x + frame.width * 0.5;
                }
                frame.dividers = new_dividers;
            }

            kept_ranges.push((
                start_idx,
                end_idx,
                frame.x,
                frame.x + frame.width,
                frame.y,
                frame.y + frame.height,
            ));
        } else {
            let min_frame_y = lifeline_start + 6.0;
            if frame.y < min_frame_y {
                let dy = min_frame_y - frame.y;
                frame.y = min_frame_y;
                frame.height = (frame.height - dy).max(24.0);
                frame.label_box.1 += dy;
                frame.label.y += dy;
                if let Some(first) = frame.section_labels.first_mut() {
                    first.y += dy;
                }
            }
        }

        layout.width = layout.width.max(frame.x + frame.width + 12.0);
        kept_frames.push(frame);
    }

    let mut highlights = Vec::with_capacity(raw_rects.len());
    let mut prev_rect_bottom: Option<f32> = None;
    for (range, frame) in raw_rects {
        let raw_color = frame
            .section_labels
            .first()
            .map(|label| label.text.lines.join(" "))
            .unwrap_or_default();
        let (fill, opacity) = parse_rect_color(&raw_color, &theme.primary_color, is_dark);

        let (x, width, mut y, mut bottom) = if let Some((start_idx, end_idx)) = range
            && let Some((mut min_x, mut max_x, mut min_y, mut max_y)) = range_content_bounds(
                &layout.edges,
                &seq.notes,
                start_idx,
                end_idx,
                theme.font_size,
            ) {
            // Also enclose any inner `alt`/`opt`/`loop` frames contained within this `rect`.
            for &(fs, fe, fx0, fx1, fy0, fy1) in &kept_ranges {
                if fs >= start_idx && fe <= end_idx {
                    min_x = min_x.min(fx0);
                    max_x = max_x.max(fx1);
                    min_y = min_y.min(fy0);
                    max_y = max_y.max(fy1);
                }
            }
            let rx = frame.x.min(min_x - 10.0).max(2.0);
            let r_right = (frame.x + frame.width).max(max_x + 10.0);
            (
                rx,
                (r_right - rx).max(24.0),
                (min_y - 10.0).max(lifeline_start + 4.0),
                (max_y + 10.0).min(lifeline_end - 4.0),
            )
        } else {
            let trim_top = (frame.height - 28.0).clamp(0.0, 46.0);
            let ry = (frame.y + trim_top).max(lifeline_start + 4.0);
            let rb = (frame.y + frame.height).min(lifeline_end - 4.0);
            (frame.x, frame.width, ry, rb)
        };

        if let Some(prev_b) = prev_rect_bottom
            && y < prev_b + 4.0
            && bottom > prev_b + 20.0
        {
            y = prev_b + 4.0;
        }
        bottom = bottom.max(y + 16.0);
        prev_rect_bottom = Some(bottom);

        layout.width = layout.width.max(x + width + 8.0);
        highlights.push(RectHighlight {
            x,
            y,
            width,
            height: bottom - y,
            fill,
            opacity,
        });
    }

    seq.frames = kept_frames;
    highlights
}

fn parse_rect_color(raw: &str, fallback: &str, is_dark: bool) -> (String, f32) {
    let trimmed = raw
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    let lower = trimmed.to_ascii_lowercase();

    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 4
            && let (Ok(r), Ok(g), Ok(b), Ok(a)) = (
                parts[0].parse::<u8>(),
                parts[1].parse::<u8>(),
                parts[2].parse::<u8>(),
                parts[3].parse::<f32>(),
            )
            && a.is_finite()
        {
            let opacity = if is_dark {
                a.clamp(0.08, 0.22)
            } else {
                a.clamp(0.05, 1.0)
            };
            return (format!("rgb({r}, {g}, {b})"), opacity);
        }
    }

    if let Some(inner) = lower
        .strip_prefix("rgb(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 3
            && let (Ok(r), Ok(g), Ok(b)) = (
                parts[0].parse::<u8>(),
                parts[1].parse::<u8>(),
                parts[2].parse::<u8>(),
            )
        {
            let opacity = if is_dark { 0.14 } else { 0.85 };
            return (format!("rgb({r}, {g}, {b})"), opacity);
        }
    }

    if let Some(hex) = lower.strip_prefix('#')
        && matches!(hex.len(), 3 | 6)
        && hex.chars().all(|c| c.is_ascii_hexdigit())
    {
        return (lower, if is_dark { 0.14 } else { 0.75 });
    }

    if !lower.is_empty() && lower.len() <= 32 && lower.chars().all(|c| c.is_ascii_alphabetic()) {
        return (lower, if is_dark { 0.14 } else { 0.65 });
    }

    (fallback.to_string(), 0.14)
}
