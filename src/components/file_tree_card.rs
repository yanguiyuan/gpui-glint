use std::collections::HashSet;
use std::time::Duration;

use super::{CodeCard, Icon, IconButton};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    ClipboardItem, Context, Entity, EventEmitter, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb,
    rgba,
};
use serde::Deserialize;

/// Git-like status marker for a node in [`FileTreeCard`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileTreeStatus {
    Added,
    Modified,
    Deleted,
    #[default]
    Normal,
}

impl FileTreeStatus {
    fn from_marker(raw: &str) -> Option<Self> {
        let mut buf = [0u8; 32];
        match crate::ascii::lower_stack(raw.trim(), &mut buf) {
            Some("a" | "add" | "added" | "new") => Some(Self::Added),
            Some("m" | "mod" | "modified" | "changed") => Some(Self::Modified),
            Some("d" | "del" | "deleted" | "removed") => Some(Self::Deleted),
            _ => None,
        }
    }

    fn badge(self, theme: ThemePreset) -> Option<(&'static str, u32, u32)> {
        let t = theme.tokens();
        match self {
            Self::Added => Some(("A", t.success, t.success_tint)),
            Self::Modified => Some(("M", t.warning, t.warning_tint)),
            Self::Deleted => Some(("D", t.danger, t.danger_tint)),
            Self::Normal => None,
        }
    }
}

/// A file or directory node in a [`FileTreeCard`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileTreeNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub status: FileTreeStatus,
    pub note: Option<String>,
    pub children: Vec<FileTreeNode>,
}

/// Parsed specification of a `tree` / `filetree` fenced block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileTreeSpec {
    pub title: Option<String>,
    pub nodes: Vec<FileTreeNode>,
}

/// Events emitted by [`FileTreeCard`].
#[derive(Clone, Debug)]
pub enum FileTreeEvent {
    OpenPath(SharedString),
}

#[derive(Deserialize)]
struct JsonTreeNode {
    name: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    is_dir: Option<bool>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    children: Vec<JsonTreeNode>,
}

#[derive(Deserialize)]
struct JsonTreeSpec {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    nodes: Vec<JsonTreeNode>,
}

fn convert_json_node(raw: JsonTreeNode, prefix: &str) -> FileTreeNode {
    let clean_name = raw.name.trim_end_matches('/').to_owned();
    let is_dir = raw
        .is_dir
        .unwrap_or_else(|| raw.name.ends_with('/') || !raw.children.is_empty());
    let path = raw.path.unwrap_or_else(|| {
        if prefix.is_empty() {
            clean_name.clone()
        } else {
            format!("{prefix}/{clean_name}")
        }
    });
    let children = raw
        .children
        .into_iter()
        .map(|c| convert_json_node(c, &path))
        .collect();
    FileTreeNode {
        name: clean_name,
        path,
        is_dir,
        status: raw
            .status
            .as_deref()
            .and_then(FileTreeStatus::from_marker)
            .unwrap_or_default(),
        note: raw.note.filter(|n| !n.trim().is_empty()),
        children,
    }
}

/// Streaming-safe parser for `tree` / `filetree` fenced blocks.
///
/// Accepts indented lines or ASCII box-drawing prefixes (`├──`, `└──`, `│`).
/// Optional `[A]`/`[added]`/`[M]`/`[modified]`/`[D]`/`[deleted]` tags and `# note` comments are extracted.
pub fn parse_file_tree(source: &str) -> FileTreeSpec {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return FileTreeSpec::default();
    }
    if trimmed.starts_with('{')
        && let Ok(raw) = serde_json::from_str::<JsonTreeSpec>(trimmed)
    {
        return FileTreeSpec {
            title: raw.title,
            nodes: raw
                .nodes
                .into_iter()
                .map(|n| convert_json_node(n, ""))
                .collect(),
        };
    }

    let mut title: Option<String> = None;
    let mut flat: Vec<(usize, String, bool, FileTreeStatus, Option<String>)> = Vec::new();

    for raw_line in source.lines() {
        let stripped_right = raw_line.trim_end();
        if stripped_right.trim().is_empty() {
            continue;
        }
        if flat.is_empty()
            && let Some(rest) = stripped_right.trim().strip_prefix("title:")
        {
            let t = rest.trim().trim_matches('"').trim_matches('\'');
            if !t.is_empty() {
                title = Some(t.to_owned());
            }
            continue;
        }
        let (depth, body) = parse_tree_line_prefix(stripped_right);
        let body = body.trim();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }

        // Split trailing `# note`
        let (before_note, note) = match body.split_once('#') {
            Some((left, right)) => {
                let n = right.trim();
                (left.trim(), (!n.is_empty()).then(|| n.to_owned()))
            }
            None => (body, None),
        };

        // Extract optional `[status]` suffix
        let mut status = FileTreeStatus::Normal;
        let mut name_part = before_note;
        if let Some(open) = before_note.rfind('[')
            && before_note.ends_with(']')
        {
            let marker = &before_note[open + 1..before_note.len() - 1];
            if let Some(parsed) = FileTreeStatus::from_marker(marker) {
                status = parsed;
                name_part = before_note[..open].trim();
            }
        }
        if name_part.is_empty() {
            continue;
        }
        let is_dir = name_part.ends_with('/');
        let name = name_part.trim_end_matches('/').to_owned();
        flat.push((depth, name, is_dir, status, note));
    }

    let nodes = build_tree(&flat, 0, "");
    FileTreeSpec { title, nodes }
}

fn parse_tree_line_prefix(line: &str) -> (usize, &str) {
    let mut byte_idx = 0usize;
    let mut col = 0usize;
    let rest = line;
    let mut chars = rest.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        match ch {
            ' ' => {
                col += 1;
                byte_idx = idx + ch.len_utf8();
            }
            '\t' => {
                col += 2;
                byte_idx = idx + ch.len_utf8();
            }
            '│' | '├' | '└' | '─' | '|' | '+' | '`' => {
                col += 1;
                byte_idx = idx + ch.len_utf8();
            }
            '-' if col > 0 => {
                col += 1;
                byte_idx = idx + ch.len_utf8();
            }
            _ => break,
        }
    }
    (col / 2, &rest[byte_idx..])
}

fn build_tree(
    flat: &[(usize, String, bool, FileTreeStatus, Option<String>)],
    base_idx: usize,
    prefix: &str,
) -> Vec<FileTreeNode> {
    if flat.is_empty() {
        return Vec::new();
    }
    let mut roots: Vec<FileTreeNode> = Vec::new();
    let mut stack: Vec<(usize, Vec<usize>)> = Vec::new(); // (depth, path indices into roots)
    let _ = (base_idx, prefix);

    for (depth, name, explicit_dir, status, note) in flat {
        while stack.last().is_some_and(|(d, _)| *d >= *depth) {
            stack.pop();
        }
        let parent_path = if let Some((_, indices)) = stack.last() {
            get_node_mut(&mut roots, indices).path.clone()
        } else {
            String::new()
        };
        let full_path = if parent_path.is_empty() {
            name.clone()
        } else {
            format!("{parent_path}/{name}")
        };
        let node = FileTreeNode {
            name: name.clone(),
            path: full_path,
            is_dir: *explicit_dir,
            status: *status,
            note: note.clone(),
            children: Vec::new(),
        };
        let next_indices = if let Some((_, indices)) = stack.last() {
            let parent = get_node_mut(&mut roots, indices);
            parent.is_dir = true;
            let idx = parent.children.len();
            parent.children.push(node);
            let mut next = indices.clone();
            next.push(idx);
            next
        } else {
            let idx = roots.len();
            roots.push(node);
            vec![idx]
        };
        stack.push((*depth, next_indices));
    }
    roots
}

fn get_node_mut<'a>(roots: &'a mut [FileTreeNode], indices: &[usize]) -> &'a mut FileTreeNode {
    let mut cur = &mut roots[indices[0]];
    for &idx in &indices[1..] {
        cur = &mut cur.children[idx];
    }
    cur
}

/// Interactive collapsible directory tree card emitting `FileTreeEvent::OpenPath` on file click.
pub struct FileTreeCard {
    source: String,
    spec: FileTreeSpec,
    collapsed: HashSet<String>,
    show_all: bool,
    show_source: bool,
    theme: Option<ThemePreset>,
    source_editor: Option<Entity<CodeCard>>,
    copied: bool,
    hovered: bool,
}

impl EventEmitter<FileTreeEvent> for FileTreeCard {}

impl FileTreeCard {
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let spec = parse_file_tree(&source);
        Self {
            source,
            spec,
            collapsed: HashSet::new(),
            show_all: false,
            show_source: false,
            theme: None,
            source_editor: None,
            copied: false,
            hovered: false,
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn source_editor(mut self, editor: Entity<CodeCard>) -> Self {
        self.source_editor = Some(editor);
        self
    }

    pub fn set_source(&mut self, source: impl AsRef<str>, cx: &mut Context<Self>) {
        let source = source.as_ref();
        if self.source != source {
            self.source = source.to_owned();
            self.spec = parse_file_tree(&self.source);
            cx.notify();
        }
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

    pub fn spec(&self) -> &FileTreeSpec {
        &self.spec
    }

    fn render_nodes(
        &self,
        nodes: &[FileTreeNode],
        depth: usize,
        out: &mut Vec<gpui::Stateful<gpui::Div>>,
        cx: &mut Context<Self>,
    ) {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();

        for node in nodes {
            let is_collapsed = node.is_dir && self.collapsed.contains(&node.path);
            let icon = if node.is_dir {
                if is_collapsed {
                    Icon::Folder
                } else {
                    Icon::FolderOpen
                }
            } else {
                Icon::for_file_name(&node.name)
            };
            let icon_color = if node.is_dir {
                t.accent
            } else {
                Icon::color_for_file_name(&node.name).unwrap_or(t.text_muted)
            };
            let path_key = node.path.clone();
            let is_dir = node.is_dir;

            let mut row = div()
                .id(SharedString::from(format!("tree-row-{}", node.path)))
                .h(px(26.))
                .pl(px(10. + depth as f32 * 16.))
                .pr_3()
                .flex()
                .items_center()
                .gap_1p5()
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(t.surface_hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if is_dir {
                        if !this.collapsed.remove(&path_key) {
                            this.collapsed.insert(path_key.clone());
                        }
                        cx.notify();
                    } else {
                        cx.emit(FileTreeEvent::OpenPath(path_key.clone().into()));
                    }
                }));

            if node.is_dir {
                let chevron = if is_collapsed {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                };
                row = row.child(chevron.render(12.).text_color(rgb(t.text_muted)));
            } else {
                row = row.child(div().w(px(12.)).flex_shrink_0());
            }

            row = row
                .child(icon.render(14.).text_color(rgb(icon_color)))
                .child(
                    div()
                        .font_family(crate::code_font::family())
                        .text_size(px(12.))
                        .text_color(rgb(t.text))
                        .when(node.status == FileTreeStatus::Deleted, |el| {
                            el.line_through().text_color(rgb(t.text_muted))
                        })
                        .child(node.name.clone()),
                );

            if let Some((tag, fg, bg)) = node.status.badge(theme) {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .px(px(5.))
                        .py(px(0.5))
                        .rounded(px(4.))
                        .bg(rgb(bg))
                        .font_family(crate::code_font::family())
                        .text_size(px(10.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(fg))
                        .child(tag),
                );
            }

            if let Some(note) = &node.note {
                row = row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .ml_1()
                        .text_size(px(11.))
                        .text_color(rgb(t.text_muted))
                        .child(note.clone()),
                );
            }

            out.push(row);

            if node.is_dir && !is_collapsed {
                self.render_nodes(&node.children, depth + 1, out, cx);
            }
        }
    }
}

impl Render for FileTreeCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let t = theme.tokens();
        let p = theme.palette();
        let has_editor = self.source_editor.is_some();
        let has_custom_title = self.spec.title.is_some();
        let show_chrome = self.hovered || self.show_source;

        let mut controls = div()
            .flex()
            .items_center()
            .gap_1p5()
            .when(!show_chrome, |el| el.opacity(0.));
        if has_editor {
            let toggle_entity = cx.entity();
            let toggle_label = if self.show_source { "树图" } else { "源码" };
            controls = controls.child(
                div()
                    .id("tree-card-source-toggle")
                    .h(px(22.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_secondary))
                    .bg(rgb(if self.show_source {
                        t.accent_tint
                    } else {
                        t.surface_hover
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        toggle_entity.update(cx, |this, cx| {
                            this.show_source = !this.show_source;
                            cx.notify();
                        });
                    })
                    .child(toggle_label),
            );
        }
        controls = controls.child(
            IconButton::new(
                if self.copied { Icon::Check } else { Icon::Copy },
                "复制目录树",
            )
            .render()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(this.source.clone()));
                this.copied = true;
                cx.notify();
                cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1200))
                        .await;
                    let _ = view.update(cx, |this, cx| {
                        this.copied = false;
                        cx.notify();
                    });
                })
                .detach();
            })),
        );

        let header = div()
            .h(px(35.))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(if show_chrome {
                rgb(t.surface_subtle)
            } else {
                rgba(0x00000000)
            })
            .border_b_1()
            .border_color(if show_chrome {
                rgb(t.border_subtle)
            } else {
                rgba(0x00000000)
            })
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!show_chrome && !has_custom_title, |el| el.opacity(0.))
                    .child(Icon::FolderOpen.render(14.).text_color(rgb(t.text_muted)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(t.text))
                            .child(
                                self.spec
                                    .title
                                    .clone()
                                    .unwrap_or_else(|| "目录结构".to_owned()),
                            ),
                    ),
            )
            .child(controls);

        let frame = div()
            .id("glass-file-tree-card")
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .rounded(px(9.))
            .border_1()
            .border_color(if show_chrome {
                rgb(t.border_subtle)
            } else {
                rgba(0x00000000)
            })
            .bg(if show_chrome {
                rgb(p.surface)
            } else {
                rgba(0x00000000)
            })
            .overflow_hidden()
            .on_hover(cx.listener(|this, hovered, _, cx| {
                if this.hovered != *hovered {
                    this.hovered = *hovered;
                    cx.notify();
                }
            }))
            .child(header);

        if self.show_source
            && let Some(editor) = &self.source_editor
        {
            return frame.child(editor.clone());
        }

        if self.spec.nodes.is_empty() {
            return frame.child(
                div()
                    .p_3()
                    .font_family(crate::code_font::family())
                    .text_size(px(12.))
                    .text_color(rgb(t.text_muted))
                    .child(if self.source.trim().is_empty() {
                        "暂无目录内容".to_owned()
                    } else {
                        self.source.trim().to_owned()
                    }),
            );
        }

        const MAX_VISIBLE_ROWS: usize = 80;
        let mut rows = Vec::new();
        self.render_nodes(&self.spec.nodes, 0, &mut rows, cx);
        let total = rows.len();
        let mut body = div().w_full().flex().flex_col().gap(px(1.)).p_2();
        let limit = if self.show_all {
            total
        } else {
            total.min(MAX_VISIBLE_ROWS)
        };
        for row in rows.into_iter().take(limit) {
            body = body.child(row);
        }
        if !self.show_all && total > MAX_VISIBLE_ROWS {
            let remaining = total - MAX_VISIBLE_ROWS;
            body = body.child(
                div()
                    .id("tree-expand-all")
                    .mt_1()
                    .h(px(26.))
                    .rounded(px(6.))
                    .bg(rgb(t.surface_subtle))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .text_color(rgb(t.accent))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_all = true;
                        cx.notify();
                    }))
                    .child(format!("展开剩余 {remaining} 项")),
            );
        }
        frame.child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ascii_tree_with_statuses_and_notes() {
        let source = r#"
title: 模块改动
src/
├── components/
│   ├── tabs_card.rs [A] # 新增标签页卡
│   └── document.rs [modified] # 接入渲染
└── old.rs [D]
"#;
        let spec = parse_file_tree(source);
        assert_eq!(spec.title.as_deref(), Some("模块改动"));
        assert_eq!(spec.nodes.len(), 1);
        let src = &spec.nodes[0];
        assert!(src.is_dir);
        assert_eq!(src.children.len(), 2);
        let comps = &src.children[0];
        assert_eq!(comps.children[0].path, "src/components/tabs_card.rs");
        assert_eq!(comps.children[0].status, FileTreeStatus::Added);
        assert_eq!(comps.children[0].note.as_deref(), Some("新增标签页卡"));
        assert_eq!(comps.children[1].status, FileTreeStatus::Modified);
        assert_eq!(src.children[1].status, FileTreeStatus::Deleted);
    }

    #[test]
    fn parses_json_tree() {
        let json = r#"{"title":"Root","nodes":[{"name":"src","children":[{"name":"lib.rs","status":"m"}]}]}"#;
        let spec = parse_file_tree(json);
        assert_eq!(spec.nodes[0].children[0].path, "src/lib.rs");
        assert_eq!(spec.nodes[0].children[0].status, FileTreeStatus::Modified);
    }
}
