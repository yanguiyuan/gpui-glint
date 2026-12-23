use super::*;
use gpui_glint::components::{Skeleton, Switch};
use gpui_glint::paths::display_path as display_skill_path;
use std::sync::Arc;

mod context;
#[cfg(test)]
mod tests;

// Metadata is shown above the instructions. Keep YAML descriptions from
// becoming accidental Markdown headings in the reading pane.
fn skill_instructions(source: &str) -> &str {
    let source = source.trim_start_matches('\u{feff}');
    let mut lines = source.split_inclusive('\n');
    let Some(first) = lines.next().filter(|line| line.trim() == "---") else {
        return source;
    };
    let mut offset = first.len();
    for line in lines {
        offset += line.len();
        if line.trim() == "---" {
            return &source[offset..];
        }
    }
    source
}

pub enum SkillsViewEvent {
    CatalogReloaded,
}

pub struct SkillsView {
    anchor: PathBuf,
    theme: ThemePreset,
    active_project: Option<PathBuf>,
    pub(crate) catalog: Option<Arc<skills::Catalog>>,
    task: Option<Task<()>>,
    search: Entity<TextEntry>,
    notice: Option<String>,
    pub(crate) selected: Option<(String, Result<String, String>)>,
    preview: std::cell::RefCell<Option<(String, ThemePreset, Entity<gpui_glint::components::DocumentEditor>)>>,
}

impl gpui::EventEmitter<SkillsViewEvent> for SkillsView {}

impl SkillsView {
    pub fn new(anchor: PathBuf, theme: ThemePreset, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextEntry::new(cx, "搜索技能名称或描述…", "").theme(theme));
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        Self { anchor, theme, active_project: None, catalog: None, task: None, search, notice: None, selected: None, preview: std::cell::RefCell::new(None) }
    }

    pub fn set_active_project(&mut self, project: Option<PathBuf>) { self.active_project = project; }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.search.update(cx, |entry, cx| entry.set_theme(theme, cx));
        cx.notify();
    }

    pub fn clear_catalog(&mut self) {
        self.catalog = None;
        self.selected = None;
        self.preview.borrow_mut().take();
    }

    pub(super) fn preview_editor(&self, content: &str, cx: &mut Context<Self>) -> Entity<gpui_glint::components::DocumentEditor> {
        let mut slot = self.preview.borrow_mut();
        if let Some((cached, cached_theme, editor)) = slot.as_ref() && cached == content && *cached_theme == self.theme {
            return editor.clone();
        }
        let theme = self.theme;
        let root = self.active_project.clone();
        let editor = cx.new(|cx| gpui_glint::components::DocumentEditor::new(cx, content).theme(theme).link_root(root).scrollable_preview());
        *slot = Some((content.to_owned(), theme, editor.clone()));
        editor
    }

    pub fn reload_skills(&mut self, cx: &mut Context<Self>) {
        if let Some(task) = self.task.take() {
            drop(task);
        }
        let manager = skills::Manager::new(self.anchor.clone());
        let project = self.active_project.clone();
        let work = cx
            .background_executor()
            .spawn(async move { manager.catalog(project.as_deref()) });
        self.task = Some(cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.task.take() {
                    task.detach();
                }
                match result {
                    Ok(catalog) => {
                        this.selected = this
                            .selected
                            .as_ref()
                            .filter(|(id, _)| catalog.skills.iter().any(|skill| skill.id == *id))
                            .map(|(id, _)| (id.clone(), catalog.preview(id)));
                        this.catalog = Some(Arc::new(catalog));
                        this.notice = None;
                        cx.emit(SkillsViewEvent::CatalogReloaded);
                    }
                    Err(error) => this.notice = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn choose_skills_root(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("添加技能目录".into()),
        });
        cx.spawn(async move |weak, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = weak.update(cx, |this, cx| {
                match skills::Manager::new(this.anchor.clone()).add_root(&path) {
                    Ok(()) => this.reload_skills(cx),
                    Err(error) => {
                        this.notice = Some(error);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
    fn open_skill_preview(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(catalog) = &self.catalog {
            let content = catalog.preview(&id);
            self.selected = Some((id, content));
            self.preview.borrow_mut().take();
            cx.notify();
        }
    }
}

impl gpui::Render for SkillsView {
    fn render(&mut self, _window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let state = &*self;
        let query = state.search.read(cx).value().trim().to_lowercase();
        let header = div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("技能"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .text_ellipsis()
                            .child("查看技能指令，提问时用 $技能名 指定使用"),
                    )
                    .child(
                        Button::new(if state.task.is_some() {
                            "正在扫描…"
                        } else {
                            "刷新技能"
                        })
                        .size(gpui_glint::components::ButtonSize::Small)
                        .kind(ButtonKind::Gray)
                        .theme(self.theme)
                        .render()
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _, _, cx| this.reload_skills(cx))),
                    )
                    .child(
                        Button::new("添加技能目录")
                            .size(gpui_glint::components::ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .flex_shrink_0()
                            .on_click(cx.listener(|this, _, _, cx| this.choose_skills_root(cx))),
                    ),
            )
            .when_some(state.notice.clone(), |page, notice| {
                page.child(
                    div()
                        .p_3()
                        .rounded(px(8.))
                        .bg(rgb(p.surface_subtle))
                        .child(notice),
                )
            });

        let mut list = div()
            .id("skills-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2();
        if let Some(catalog) = &state.catalog {
            let filtered: Vec<_> = catalog
                .skills
                .iter()
                .filter(|skill| {
                    query.is_empty()
                        || skill.name.to_lowercase().contains(&query)
                        || skill.description.to_lowercase().contains(&query)
                })
                .collect();
            list = list.child(
                div()
                    .px_2()
                    .py_2()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(format!(
                        "{} 项技能 · 已启用 {} 项",
                        catalog.skills.len(),
                        catalog.skills.iter().filter(|skill| skill.enabled).count()
                    )),
            );
            if filtered.is_empty() {
                list = list.child(div().p_3().text_color(rgb(p.text_muted)).child(
                    if catalog.skills.is_empty() {
                        "尚未发现技能，请添加包含 SKILL.md 的目录。"
                    } else {
                        "没有匹配的技能，试试其他关键词。"
                    },
                ));
            }
            for skill in filtered {
                let id = skill.id.clone();
                let selected = state
                    .selected
                    .as_ref()
                    .is_some_and(|(id, _)| id == &skill.id);
                list = list.child(
                    div()
                        .id(SharedString::from(format!("skill:{}", skill.id)))
                        .debug_selector(move || format!("skill:{id}"))
                        .p_3()
                        .flex_shrink_0()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(if selected { p.accent } else { p.border }))
                        .bg(rgb(if selected { p.accent_tint } else { p.panel }))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_ellipsis()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(skill.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(rgb(p.text_muted))
                                        .child(if skill.enabled {
                                            skill.source.clone()
                                        } else {
                                            format!("{} · 已停用", skill.source)
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(preview_line(&skill.description, 85)),
                        )
                        .on_click({
                            let id = skill.id.clone();
                            cx.listener(move |this, _, _, cx| {
                                this.open_skill_preview(id.clone(), cx);
                            })
                        }),
                );
            }
            list = list.child(
                div()
                    .mt_4()
                    .px_2()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("扫描目录"),
            );
            list = list.child(
                div()
                    .px_2()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("同名技能优先使用项目版本"),
            );
            for (path, source) in &catalog.roots {
                let remove = path.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("skill-root:{}", path.display())))
                        .p_2()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(format!("{source} · {}", display_skill_path(path))),
                        )
                        .when(source == "自定义", |row| {
                            row.child(
                                Button::new("移除目录")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        match skills::Manager::new(this.anchor.clone())
                                            .remove_root(&remove)
                                        {
                                            Ok(()) => this.reload_skills(cx),
                                            Err(error) => {
                                                this.notice = Some(error);
                                                cx.notify();
                                            }
                                        }
                                    })),
                            )
                        }),
                );
            }
            for warning in &catalog.warnings {
                list = list.child(
                    div()
                        .p_2()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(warning.clone()),
                );
            }
        } else {
            if state.task.is_some() {
                list = list.child(
                    div()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .debug_selector(|| "skills-loading-skeleton".into())
                        .children((0..5usize).map(|index| {
                            div()
                                .flex()
                                .gap_3()
                                .child(
                                    Skeleton::new(("skill-icon-loading", index))
                                        .width(24.)
                                        .height(24.)
                                        .theme(self.theme),
                                )
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Skeleton::new(("skill-text-loading", index))
                                            .lines(2)
                                            .height(12.)
                                            .gap(8.)
                                            .theme(self.theme),
                                    ),
                                )
                        })),
                );
            } else {
                list = list.child(
                    div()
                        .p_3()
                        .text_color(rgb(p.text_muted))
                        .child("点击刷新技能加载列表。"),
                );
            }
        }
        let sidebar = div()
            .w(gpui::relative(0.36))
            .min_w(px(240.))
            .max_w(px(380.))
            .h_full()
            .flex_shrink_0()
            .min_h_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(p.border))
            .child(
                div().p_3().flex_shrink_0().child(
                    SearchInput::new("搜索技能")
                        .control(state.search.clone())
                        .theme(self.theme)
                        .render()
                        .w_full(),
                ),
            )
            .child(list);
        let mut detail = div()
            .id("skill-detail")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(p.panel));
        if let Some(((id, content), skill)) = state.selected.as_ref().and_then(|selection| {
            state
                .catalog
                .as_ref()?
                .skills
                .iter()
                .find(|skill| skill.id == selection.0)
                .map(|skill| (selection, skill))
        }) {
            let weak = cx.entity().downgrade();
            let toggle_id = id.clone();
            detail = detail.child(
                div()
                    .p_4()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(18.))
                                    .text_ellipsis()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(skill.name.clone()),
                            )
                            .child(
                                Switch::new("启用")
                                    .checked(skill.enabled)
                                    .theme(self.theme)
                                    .on_change(move |enabled, _, cx| {
                                        let _ =
                                            weak.update(cx, |this, cx| match skills::Manager::new(
                                                this.anchor.clone(),
                                            )
                                            .set_enabled(&toggle_id, enabled)
                                            {
                                                Ok(()) => this.reload_skills(cx),
                                                Err(error) => {
                                                    this.notice = Some(error);
                                                    cx.notify();
                                                }
                                            });
                                    })
                                    .render(),
                            )
                            .child(
                                IconButton::new(Icon::Close, "关闭技能详情")
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.selected = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("{} · SKILL.md", skill.source)),
                    ),
            );
            let mut body = div()
                .id("skill-detail-scroll")
                .debug_selector(|| "skill-detail-scroll".into())
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col();
            let metadata = div()
                .id("skill-detail-metadata")
                .flex_shrink_0()
                .max_h(px(160.))
                .overflow_y_scroll()
                .p_4()
                .child(
                    div()
                        .mb_4()
                        .text_color(rgb(p.text_muted))
                        .child(skill.description.clone()),
                )
                .when_some(skill.compatibility.clone(), |body, text| {
                    body.child(
                        div()
                            .mb_3()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("兼容性：{text}")),
                    )
                })
                .child(
                    div()
                        .mb_4()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(display_skill_path(&skill.root.join("SKILL.md"))),
                );
            body = body.child(metadata);
            body = match content {
                Ok(text) => body.child(div().flex_1().min_h_0().child(
                    self.preview_editor(skill_instructions(text), cx),
                )),
                Err(error) => body.child(
                    div()
                        .p_3()
                        .rounded(px(8.))
                        .bg(rgb(p.surface_subtle))
                        .child(error.clone()),
                ),
            };
            detail = detail.child(body);
        } else {
            detail = detail
                .items_center()
                .justify_center()
                .gap_3()
                .p_6()
                .child(Icon::Workflow.render(28.).text_color(rgb(p.text_muted)))
                .child(div().font_weight(FontWeight::MEDIUM).child("选择一个技能"))
                .child(
                    div()
                        .text_color(rgb(p.text_muted))
                        .child("在左侧选择技能，在这里查看完整指令和启用状态。"),
                );
        }
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .child(sidebar)
                    .child(detail),
            )
    }
}
