//! Persistent project-wide text search panel in the project explorer sidebar.
use super::*;
use super::{ExplorerMode, ProjectFiles};
use crate::project_search_engine::{self as project_search, Job, SearchOptions, TextMatch};
use gpui::MouseButton;
use gpui_glint::components::{Icon, IconButton, TextEntry, Tooltip};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

const SIDEBAR_SEARCH_LIMIT: usize = 500;
const SEARCH_ROW_HEIGHT: f32 = 26.;

#[derive(Clone)]
pub(crate) enum SearchRow {
    FileHeader {
        rel_path: SharedString,
        file_name: SharedString,
        parent_dir: Option<SharedString>,
        hit_count: usize,
        collapsed: bool,
    },
    Hit {
        rel_path: SharedString,
        line: usize,
        reference_column: Option<usize>,
        prefix: SharedString,
        matched: SharedString,
        suffix: SharedString,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReferenceMode {
    Semantic,
    Text,
}

pub(crate) struct SearchPanelState {
    pub input: Entity<TextEntry>,
    pub replace_input: Entity<TextEntry>,
    pub replace_open: bool,
    pub replace_status: Option<String>,
    pub last_input_value: String,
    pub options: SearchOptions,
    pub query: String,
    pub matches: Vec<TextMatch>,
    pub truncated: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub collapsed_files: HashSet<String>,
    pub dismissed: HashMap<String, HashSet<usize>>,
    pub selected: Option<(String, usize)>,
    pub scroll: gpui::UniformListScrollHandle,
    pub rows: Rc<Vec<SearchRow>>,
    pub file_count: usize,
    pub hit_count: usize,
    pub all_collapsed: bool,
    pub all_files: Rc<Vec<SharedString>>,
    pub debounce: Option<Task<()>>,
    pub job: Option<Job>,
    pub generation: u64,
    references: Option<ReferenceMode>,
}

impl SearchPanelState {
    pub fn new(theme: ThemePreset, cx: &mut Context<ProjectFiles>) -> Self {
        let input = cx.new(|cx| {
            TextEntry::new(cx, "在项目中搜索文本…", "")
                .font_size(12.)
                .theme(theme)
        });
        let replace_input = cx.new(|cx| {
            TextEntry::new(cx, "替换为…", "")
                .font_size(12.)
                .theme(theme)
        });
        cx.observe(&input, |this, input, cx| {
            let value = input.read(cx).value().to_owned();
            if value == this.search.last_input_value {
                return;
            }
            this.search.last_input_value = value.clone();
            this.schedule_sidebar_search(value, cx);
        })
        .detach();
        Self {
            input,
            replace_input,
            replace_open: false,
            replace_status: None,
            last_input_value: String::new(),
            options: SearchOptions::default(),
            query: String::new(),
            matches: Vec::new(),
            truncated: false,
            loading: false,
            error: None,
            collapsed_files: HashSet::new(),
            dismissed: HashMap::new(),
            selected: None,
            scroll: gpui::UniformListScrollHandle::new(),
            rows: Rc::new(Vec::new()),
            file_count: 0,
            hit_count: 0,
            all_collapsed: false,
            all_files: Rc::new(Vec::new()),
            debounce: None,
            job: None,
            generation: 0,
            references: None,
        }
    }

    pub fn clear_for_root(&mut self, _cx: &mut Context<ProjectFiles>) {
        self.references = None;
        self.debounce = None;
        self.job = None;
        self.generation += 1;
        self.loading = false;
        self.error = None;
        self.replace_status = None;
        self.matches.clear();
        self.truncated = false;
        self.collapsed_files.clear();
        self.dismissed.clear();
        self.selected = None;
        self.rebuild_rows();
    }

    pub fn rebuild_rows(&mut self) {
        let mut grouped = BTreeMap::<&str, Vec<&TextMatch>>::new();
        let mut hit_count = 0usize;
        for item in &self.matches {
            if self
                .dismissed
                .get(item.path.as_str())
                .is_some_and(|lines| lines.contains(&item.line))
            {
                continue;
            }
            grouped.entry(item.path.as_str()).or_default().push(item);
            hit_count += 1;
        }
        let file_count = grouped.len();
        let mut all_files = Vec::with_capacity(file_count);
        let mut all_collapsed = !grouped.is_empty();
        let mut rows = Vec::with_capacity(file_count + hit_count);

        for (rel_path, hits) in grouped {
            let rel_shared: SharedString = rel_path.to_owned().into();
            all_files.push(rel_shared.clone());
            let collapsed = self.collapsed_files.contains(rel_path);
            if !collapsed {
                all_collapsed = false;
            }
            let path_obj = std::path::Path::new(rel_path);
            let file_name: SharedString = path_obj
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(rel_path)
                .to_owned()
                .into();
            let parent_dir: Option<SharedString> = path_obj
                .parent()
                .and_then(|p| p.to_str())
                .filter(|p| !p.is_empty())
                .map(|p| SharedString::from(p.to_owned()));
            rows.push(SearchRow::FileHeader {
                rel_path: rel_shared.clone(),
                file_name,
                parent_dir,
                hit_count: hits.len(),
                collapsed,
            });
            if collapsed {
                continue;
            }
            for hit in hits {
                let (prefix, matched, suffix) =
                    windowed_excerpt(&hit.excerpt, hit.match_range.clone());
                rows.push(SearchRow::Hit {
                    rel_path: rel_shared.clone(),
                    line: hit.line,
                    reference_column: (self.references == Some(ReferenceMode::Semantic))
                        .then(|| hit.match_range.as_ref().map_or(0, |range| range.start)),
                    prefix: prefix.into(),
                    matched: matched.into(),
                    suffix: suffix.into(),
                });
            }
        }

        self.file_count = file_count;
        self.hit_count = hit_count;
        self.all_collapsed = all_collapsed;
        self.all_files = Rc::new(all_files);
        self.rows = Rc::new(rows);
    }

    pub fn scroll_to_selected(&self) {
        let Some((selected_path, selected_line)) = &self.selected else {
            return;
        };
        if let Some(index) = self.rows.iter().position(|row| {
            matches!(
                row,
                SearchRow::Hit { rel_path, line, .. }
                    if rel_path.as_ref() == selected_path.as_str() && *line == *selected_line
            )
        }) {
            self.scroll
                .scroll_to_item(index, gpui::ScrollStrategy::Center);
        }
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn replace_text_occurrences(
    content: &str,
    query: &str,
    replacement: &str,
    case_sensitive: bool,
    whole_word: bool,
) -> (String, usize) {
    if query.is_empty() {
        return (content.to_owned(), 0);
    }
    let ranges: Vec<Range<usize>> = if case_sensitive {
        let mut out = Vec::new();
        let mut offset = 0usize;
        while let Some(pos) = content[offset..].find(query) {
            let start = offset + pos;
            let end = start + query.len();
            out.push(start..end);
            offset = end;
        }
        out
    } else {
        // ASCII/UTF-8 safe case-insensitive scan using lowercased char offsets.
        let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
        if needle.is_empty() {
            return (content.to_owned(), 0);
        }
        let mut hay_chars: Vec<(usize, usize, char)> = Vec::new();
        for (byte_idx, ch) in content.char_indices() {
            let next_byte = byte_idx + ch.len_utf8();
            for lower in ch.to_lowercase() {
                hay_chars.push((byte_idx, next_byte, lower));
            }
        }
        let mut out = Vec::new();
        let mut i = 0usize;
        while i + needle.len() <= hay_chars.len() {
            if (0..needle.len()).all(|j| hay_chars[i + j].2 == needle[j]) {
                let start = hay_chars[i].0;
                let end = hay_chars[i + needle.len() - 1].1;
                if content.is_char_boundary(start) && content.is_char_boundary(end) {
                    out.push(start..end);
                }
                i += needle.len();
            } else {
                i += 1;
            }
        }
        out
    };

    let mut rebuilt = String::with_capacity(content.len());
    let mut cursor = 0usize;
    let mut count = 0usize;
    for r in ranges {
        if r.start < cursor {
            continue;
        }
        if whole_word {
            let left_ok = r.start == 0
                || !content[..r.start]
                    .chars()
                    .next_back()
                    .is_some_and(is_word_char);
            let right_ok = r.end == content.len()
                || !content[r.end..].chars().next().is_some_and(is_word_char);
            if !(left_ok && right_ok) {
                continue;
            }
        }
        rebuilt.push_str(&content[cursor..r.start]);
        rebuilt.push_str(replacement);
        cursor = r.end;
        count += 1;
    }
    if count == 0 {
        return (content.to_owned(), 0);
    }
    rebuilt.push_str(&content[cursor..]);
    (rebuilt, count)
}

fn windowed_excerpt(excerpt: &str, range: Option<Range<usize>>) -> (String, String, String) {
    let Some(range) = range.filter(|r| {
        !r.is_empty()
            && r.start < r.end
            && excerpt.is_char_boundary(r.start)
            && excerpt.is_char_boundary(r.end)
    }) else {
        return (excerpt.to_owned(), String::new(), String::new());
    };
    let prefix_raw = &excerpt[..range.start];
    let prefix_chars = prefix_raw.chars().count();
    let prefix = if prefix_chars > 22 {
        let skip = prefix_chars - 18;
        let byte_start = prefix_raw
            .char_indices()
            .nth(skip)
            .map_or(0, |(idx, _)| idx);
        format!("…{}", &prefix_raw[byte_start..])
    } else {
        prefix_raw.to_owned()
    };
    (
        prefix,
        excerpt[range.clone()].to_owned(),
        excerpt[range.end..].to_owned(),
    )
}

impl ProjectFiles {
    pub fn is_search_mode(&self) -> bool {
        self.mode == ExplorerMode::Search
    }

    pub(super) fn show_search(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.explorer_visible = true;
        self.mode = ExplorerMode::Search;
        if let Some(window) = window {
            window.focus(&self.search.input.focus_handle(cx), cx);
        }
        if !self.search.last_input_value.trim().is_empty()
            && self.search.matches.is_empty()
            && self.search.references.is_none()
            && !self.search.loading
        {
            self.run_sidebar_search(self.search.last_input_value.clone(), cx);
        }
        cx.notify();
    }

    pub fn sync_search_results(
        &mut self,
        query: String,
        initial_matches: Option<Vec<TextMatch>>,
        selected: Option<(String, usize)>,
        focus_mode: bool,
        cx: &mut Context<Self>,
    ) {
        self.search.references = None;
        if focus_mode {
            self.explorer_visible = true;
            self.mode = ExplorerMode::Search;
        }
        let query_changed = self.search.query != query;
        self.search.last_input_value = query.clone();
        self.search.input.update(cx, |input, cx| {
            if input.value() != query {
                input.set_value(&query, cx);
            }
        });
        if query_changed {
            self.search.dismissed.clear();
            self.search.collapsed_files.clear();
        }
        self.search.query = query.clone();
        self.search.selected = selected;
        self.search.error = None;
        if let Some(matches) = initial_matches {
            let truncated_seed = matches.len() >= 100;
            self.search.matches = matches;
            self.search.truncated = truncated_seed;
            self.search.rebuild_rows();
            self.search.scroll_to_selected();
            if truncated_seed {
                self.run_sidebar_search(query, cx);
            } else {
                self.search.loading = false;
                self.search.debounce = None;
                self.search.job = None;
            }
        } else if !query.trim().is_empty() {
            self.search.rebuild_rows();
            self.run_sidebar_search(query, cx);
        } else {
            self.search.rebuild_rows();
        }
        cx.notify();
    }

    pub(super) fn schedule_sidebar_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.search.references = None;
        self.search.debounce = None;
        self.search.job = None;
        self.search.error = None;
        if query.trim().is_empty() {
            self.search.generation += 1;
            self.search.query = query;
            self.search.matches.clear();
            self.search.truncated = false;
            self.search.loading = false;
            self.search.selected = None;
            self.search.rebuild_rows();
            cx.notify();
            return;
        }
        self.search.loading = true;
        cx.notify();
        self.search.debounce = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.search.debounce.take() {
                    task.detach();
                }
                this.run_sidebar_search(query, cx);
            });
        }));
    }

    pub(super) fn run_sidebar_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.search.references = None;
        self.search_text_with_options(query, self.search.options, cx);
    }

    pub(super) fn show_references(
        &mut self,
        query: String,
        job: Option<crate::async_job::Job<project_search::TextSearchOutput>>,
        cx: &mut Context<Self>,
    ) {
        self.search.clear_for_root(cx);
        self.explorer_visible = true;
        self.mode = ExplorerMode::Search;
        self.search.query = query.clone();
        self.search.last_input_value = query.clone();
        self.search
            .input
            .update(cx, |input, cx| input.set_value(&query, cx));
        let Some(job) = job else {
            self.reference_fallback(query, cx);
            return;
        };
        self.search.loading = true;
        self.search.references = Some(ReferenceMode::Semantic);
        let generation = self.search.generation;
        self.search.debounce = Some(cx.spawn(async move |weak, cx| {
            let result = job.result().await;
            let _ = weak.update(cx, |this, cx| {
                if generation != this.search.generation {
                    return;
                }
                if let Some(task) = this.search.debounce.take() {
                    task.detach();
                }
                match result {
                    Ok(output) => {
                        this.search.matches = output.matches;
                        this.search.truncated = output.truncated;
                        this.search.loading = false;
                        this.search.rebuild_rows();
                        cx.notify();
                    }
                    Err(_) => this.reference_fallback(query, cx),
                }
            });
        }));
        cx.notify();
    }

    fn reference_fallback(&mut self, query: String, cx: &mut Context<Self>) {
        self.search.references = Some(ReferenceMode::Text);
        self.search_text_with_options(
            query,
            SearchOptions {
                case_sensitive: true,
                whole_word: true,
                regex: false,
            },
            cx,
        );
    }

    fn search_text_with_options(
        &mut self,
        query: String,
        options: SearchOptions,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.search.debounce = None;
        self.search.job = None;
        self.search.generation += 1;
        let generation = self.search.generation;
        if query.trim().is_empty() {
            self.search.query = query;
            self.search.matches.clear();
            self.search.truncated = false;
            self.search.loading = false;
            self.search.rebuild_rows();
            cx.notify();
            return;
        }
        if self.search.query != query {
            self.search.dismissed.clear();
            self.search.collapsed_files.clear();
            self.search.selected = None;
        }
        self.search.query = query.clone();
        self.search.loading = true;
        self.search.error = None;
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel = cancelled.clone();
        let task = cx.spawn(async move |weak, cx| {
            let work_root = root.clone();
            let work_query = query.clone();
            let work = cx.background_executor().spawn(async move {
                if ssh_project::is_remote(&work_root) {
                    project_search::search_text_remote(
                        work_root,
                        work_query,
                        options,
                        SIDEBAR_SEARCH_LIMIT,
                    )
                    .await
                } else {
                    project_search::search_text(
                        &work_root,
                        &work_query,
                        options,
                        SIDEBAR_SEARCH_LIMIT,
                        &cancel,
                    )
                }
            });
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.root.as_ref() != Some(&root) || this.search.generation != generation {
                    return;
                }
                this.search.job = None;
                this.search.loading = false;
                match result {
                    Ok(output) => {
                        this.search.matches = output.matches;
                        this.search.truncated = output.truncated;
                        this.search.error = None;
                    }
                    Err(error) => {
                        this.search.matches.clear();
                        this.search.truncated = false;
                        this.search.error = Some(error);
                    }
                }
                this.search.rebuild_rows();
                this.search.scroll_to_selected();
                cx.notify();
            });
        });
        self.search.job = Some(Job {
            _task: task,
            cancelled,
        });
        cx.notify();
    }

    fn render_search_row(
        &self,
        row: &SearchRow,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = self.theme.palette();
        match row {
            SearchRow::FileHeader {
                rel_path,
                file_name,
                parent_dir,
                hit_count,
                collapsed,
            } => {
                let toggle_path = rel_path.clone();
                let header_selector = rel_path.clone();
                div()
                    .id(SharedString::from(format!(
                        "project-search-file:{rel_path}"
                    )))
                    .debug_selector(move || format!("project-search-file:{header_selector}"))
                    .h(px(SEARCH_ROW_HEIGHT))
                    .w_full()
                    .px_2()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .child(
                        Icon::disclosure(11., !collapsed)
                            .flex_shrink_0()
                            .text_color(rgb(p.text_muted)),
                    )
                    .child(Icon::for_file_name(file_name).render(14.).flex_shrink_0())
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .child(file_name.clone()),
                    )
                    .when_some(parent_dir.clone(), |row, dir| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(dir),
                        )
                    })
                    .when(parent_dir.is_none(), |row| row.child(div().flex_1()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_1p5()
                            .py(px(1.))
                            .rounded_full()
                            .bg(rgb(p.surface_subtle))
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(hit_count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.search.collapsed_files.remove(toggle_path.as_ref()) {
                            this.search.collapsed_files.insert(toggle_path.to_string());
                        }
                        this.search.rebuild_rows();
                        cx.notify();
                    }))
                    .into_any_element()
            }
            SearchRow::Hit {
                rel_path,
                line,
                reference_column,
                prefix,
                matched,
                suffix,
            } => {
                let is_selected = self
                    .search
                    .selected
                    .as_ref()
                    .is_some_and(|(p, l)| p == rel_path.as_ref() && l == line);
                let hit_selector = format!("project-search-hit:{rel_path}:{line}");
                let dismiss_selector = format!("project-search-dismiss:{rel_path}:{line}");
                let group_name: SharedString = format!("search-hit-{index}").into();
                let click_path = rel_path.clone();
                let dismiss_path = rel_path.clone();
                let open_root = self.root.clone();
                let open_rel = rel_path.clone();
                let open_line = *line;
                let column = *reference_column;
                let query_for_open = self.search.query.clone();

                let mut excerpt_row = div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex()
                    .items_center()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted));
                if !prefix.is_empty() {
                    excerpt_row = excerpt_row.child(prefix.clone());
                }
                if !matched.is_empty() {
                    excerpt_row = excerpt_row.child(
                        div()
                            .px(px(2.))
                            .rounded(px(3.))
                            .bg(rgb(p.green_tint))
                            .text_color(rgb(p.text))
                            .font_weight(FontWeight::MEDIUM)
                            .child(matched.clone()),
                    );
                }
                if !suffix.is_empty() {
                    excerpt_row = excerpt_row.child(suffix.clone());
                }

                div()
                    .id(SharedString::from(hit_selector.clone()))
                    .debug_selector(move || hit_selector.clone())
                    .group(group_name.clone())
                    .h(px(SEARCH_ROW_HEIGHT))
                    .w_full()
                    .pl(px(22.))
                    .pr_2()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .when(is_selected, |r| r.bg(rgb(p.accent_tint)))
                    .when(!is_selected, |r| r.hover(|s| s.bg(rgb(p.surface_subtle))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.search.selected = Some((click_path.to_string(), open_line));
                        if let Some(root) = &open_root {
                            let abs_path = if ssh_project::is_remote(root) {
                                ssh_project::Remote::from_path(root)
                                    .map(|remote| {
                                        PathBuf::from(remote.directory)
                                            .join(open_rel.as_ref())
                                            .to_string_lossy()
                                            .into_owned()
                                    })
                                    .unwrap_or_else(|_| open_rel.to_string())
                            } else {
                                root.join(open_rel.as_ref()).to_string_lossy().into_owned()
                            };
                            if let Some(column) = column {
                                this.open_reference(abs_path, open_line, column, cx);
                            } else {
                                this.open_search_result(
                                    abs_path,
                                    Some(open_line),
                                    query_for_open.clone(),
                                    cx,
                                );
                            }
                        }
                        cx.notify();
                    }))
                    .child(excerpt_row)
                    .child(
                        div()
                            .w(px(36.))
                            .h(px(18.))
                            .flex_shrink_0()
                            .relative()
                            .child(
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .opacity(1.)
                                    .group_hover(group_name.clone(), |s| s.opacity(0.))
                                    .text_size(px(10.5))
                                    .font_family("Menlo")
                                    .text_color(rgb(p.text_muted))
                                    .child(open_line.to_string()),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(dismiss_selector.clone()))
                                    .debug_selector(move || dismiss_selector.clone())
                                    .absolute()
                                    .right_0()
                                    .top_0()
                                    .size(px(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .opacity(0.)
                                    .group_hover(group_name, |s| s.opacity(1.))
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| s.bg(rgb(p.border)).text_color(rgb(p.text)))
                                    .child(Icon::Close.render(10.))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.search
                                            .dismissed
                                            .entry(dismiss_path.to_string())
                                            .or_default()
                                            .insert(open_line);
                                        if this.search.selected.as_ref().is_some_and(|(p, l)| {
                                            p == dismiss_path.as_ref() && *l == open_line
                                        }) {
                                            this.search.selected = None;
                                        }
                                        this.search.rebuild_rows();
                                        cx.notify();
                                    })),
                            ),
                    )
                    .into_any_element()
            }
        }
    }

    pub(super) fn replace_all_in_project(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let query = self.search.query.trim().to_owned();
        if query.is_empty() || self.search.matches.is_empty() {
            return;
        }
        if self.search.options.regex {
            self.search.error = Some("批量替换暂不支持正则模式，请先关闭 .* 选项".to_owned());
            cx.notify();
            return;
        }
        let replacement = self.search.replace_input.read(cx).value().to_owned();
        let case_sensitive = self.search.options.case_sensitive;
        let whole_word = self.search.options.whole_word;

        let mut target_files: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        for item in &self.search.matches {
            if self
                .search
                .dismissed
                .get(item.path.as_str())
                .is_some_and(|lines| lines.contains(&item.line))
            {
                continue;
            }
            if seen.insert(item.path.clone()) {
                target_files.push(item.path.clone());
            }
        }

        let mut changed_files = 0usize;
        let mut total_replacements = 0usize;
        for rel in &target_files {
            let abs = root.join(rel);
            let Ok(content) = std::fs::read_to_string(&abs) else {
                continue;
            };
            let (replaced, count) = replace_text_occurrences(
                &content,
                &query,
                &replacement,
                case_sensitive,
                whole_word,
            );
            if count == 0 {
                continue;
            }
            if std::fs::write(&abs, replaced.as_bytes()).is_ok() {
                changed_files += 1;
                total_replacements += count;
            }
        }

        if changed_files > 0 {
            self.reload_open_clean_files(cx);
            self.search.replace_status = Some(format!(
                "已替换 {changed_files} 个文件中的 {total_replacements} 处"
            ));
            let refresh_query = self.search.last_input_value.clone();
            self.run_sidebar_search(refresh_query, cx);
        } else {
            self.search.replace_status = Some("没有可替换的匹配项".to_owned());
            cx.notify();
        }
    }

    pub(super) fn search_sidebar_panel(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.theme.palette();
        let file_count = self.search.file_count;
        let hit_count = self.search.hit_count;
        let all_collapsed = self.search.all_collapsed;

        let option_button =
            |id: &'static str,
             selector: &'static str,
             text: &'static str,
             tip: &'static str,
             active: bool,
             cx: &mut Context<Self>,
             on_toggle: Box<dyn Fn(&mut ProjectFiles, &mut Context<ProjectFiles>)>| {
                let button = div()
                    .id(id)
                    .debug_selector(move || selector.into())
                    .h(px(22.))
                    .px_1p5()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .text_size(px(11.))
                    .font_family("Menlo")
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .bg(rgb(if active {
                        p.accent_tint
                    } else if self.theme.is_dark() {
                        0x00000000
                    } else {
                        p.surface
                    }))
                    .text_color(rgb(if active { p.accent } else { p.text_muted }))
                    .hover(|s| {
                        s.bg(rgb(if active {
                            p.accent_tint
                        } else {
                            p.surface_subtle
                        }))
                    })
                    .child(text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_toggle(this, cx);
                        let query = this.search.last_input_value.clone();
                        this.run_sidebar_search(query, cx);
                    }));
                Tooltip::new(button, tip).theme(self.theme).render(cx)
            };

        let search_box = div().px_3().pt_2p5().pb_1p5().child(
            div()
                .h(px(30.))
                .w_full()
                .px_2()
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    Icon::Search
                        .render(13.)
                        .flex_shrink_0()
                        .text_color(rgb(p.text_muted)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "project-search-input".into())
                        .child(self.search.input.clone()),
                )
                .child(option_button(
                    "project-search-case",
                    "project-search-case",
                    "Aa",
                    "区分大小写",
                    self.search.options.case_sensitive,
                    cx,
                    Box::new(|this, _| {
                        this.search.options.case_sensitive = !this.search.options.case_sensitive
                    }),
                ))
                .child(option_button(
                    "project-search-word",
                    "project-search-word",
                    "ab",
                    "全词匹配",
                    self.search.options.whole_word,
                    cx,
                    Box::new(|this, _| {
                        this.search.options.whole_word = !this.search.options.whole_word
                    }),
                ))
                .child(option_button(
                    "project-search-regex",
                    "project-search-regex",
                    ".*",
                    "正则表达式",
                    self.search.options.regex,
                    cx,
                    Box::new(|this, _| this.search.options.regex = !this.search.options.regex),
                ))
                .child(
                    Tooltip::new(
                        div()
                            .id("project-search-toggle-replace")
                            .h(px(22.))
                            .px_1p5()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(5.))
                            .text_size(px(11.))
                            .cursor_pointer()
                            .bg(rgb(if self.search.replace_open {
                                p.accent_tint
                            } else if self.theme.is_dark() {
                                0x00000000
                            } else {
                                p.surface
                            }))
                            .text_color(rgb(if self.search.replace_open {
                                p.accent
                            } else {
                                p.text_muted
                            }))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .child("替换")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.search.replace_open = !this.search.replace_open;
                                if this.search.replace_open {
                                    window.focus(&this.search.replace_input.focus_handle(cx), cx);
                                }
                                cx.notify();
                            })),
                        "展开/折叠全局替换",
                    )
                    .theme(self.theme)
                    .render(cx),
                ),
        );

        let can_replace = hit_count > 0 && !self.search.loading && self.search.references.is_none();
        let replace_box = self.search.replace_open.then(|| {
            div()
                .px_3()
                .pb_1p5()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .h(px(28.))
                        .flex_1()
                        .min_w_0()
                        .px_2()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface))
                        .flex()
                        .items_center()
                        .child(self.search.replace_input.clone()),
                )
                .child(
                    div()
                        .id("project-search-replace-all")
                        .h(px(28.))
                        .px_2()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface))
                        .flex()
                        .items_center()
                        .text_size(px(11.))
                        .text_color(rgb(if can_replace { p.text } else { p.text_muted }))
                        .when(can_replace, |btn| {
                            btn.cursor_pointer()
                                .hover(|s| s.bg(rgb(p.surface_subtle)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.replace_all_in_project(cx);
                                }))
                        })
                        .child("全部替换"),
                )
        });

        let summary_text = if self.search.loading {
            "正在搜索项目…".to_owned()
        } else if let Some(error) = &self.search.error {
            error.clone()
        } else if let Some(status) = &self.search.replace_status {
            status.clone()
        } else if self.search.query.trim().is_empty() {
            "输入关键词或从 ⌘K 跳转查看结果".to_owned()
        } else if hit_count == 0 {
            "没有找到匹配结果".to_owned()
        } else if self.search.truncated {
            format!("{file_count} 个文件中有 {hit_count}+ 个结果")
        } else {
            format!("{file_count} 个文件中有 {hit_count} 个结果")
        };

        let summary_text = match self.search.references {
            Some(ReferenceMode::Semantic) => format!("项目引用 · {summary_text}"),
            Some(ReferenceMode::Text) => format!("全词搜索（非语义引用） · {summary_text}"),
            None => summary_text,
        };
        let toolbar = div()
            .px_3()
            .pb_1p5()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .debug_selector(|| "project-search-summary".into())
                    .text_size(px(11.))
                    .text_color(rgb(if self.search.error.is_some() {
                        0xd9342b
                    } else {
                        p.text_muted
                    }))
                    .child(summary_text),
            )
            .child(
                IconButton::new(Icon::Refresh, "重新搜索")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .size(px(24.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let query = this.search.last_input_value.clone();
                        this.run_sidebar_search(query, cx);
                    })),
            )
            .when(file_count > 0, |row| {
                let paths = self.search.all_files.clone();
                row.child(
                    IconButton::new(
                        if all_collapsed {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronUp
                        },
                        if all_collapsed {
                            "展开全部文件"
                        } else {
                            "折叠全部文件"
                        },
                    )
                    .plain()
                    .theme(self.theme)
                    .render()
                    .size(px(24.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if all_collapsed {
                            this.search.collapsed_files.clear();
                        } else {
                            for path in paths.iter() {
                                this.search.collapsed_files.insert(path.to_string());
                            }
                        }
                        this.search.rebuild_rows();
                        cx.notify();
                    })),
                )
            })
            .when(
                !self.search.matches.is_empty() || !self.search.last_input_value.is_empty(),
                |row| {
                    row.child(
                        IconButton::new(Icon::Close, "清空搜索")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .size(px(24.))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.search.last_input_value.clear();
                                this.search.input.update(cx, |e, cx| e.set_value("", cx));
                                this.schedule_sidebar_search(String::new(), cx);
                            })),
                    )
                },
            );

        let rows = self.search.rows.clone();
        let row_count = rows.len();
        let list = div()
            .id("project-search-results")
            .flex_1()
            .min_h_0()
            .w_full()
            .px_2()
            .pb_2()
            .child(
                gpui::uniform_list(
                    "project-search-results-list",
                    row_count,
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        range
                            .map(|index| this.render_search_row(&rows[index], index, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .track_scroll(&self.search.scroll),
            );

        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(search_box)
            .children(replace_box)
            .child(toolbar)
            .child(list)
            .into_any_element()
    }
}
