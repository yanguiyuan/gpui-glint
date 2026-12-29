use super::*;
use crate::code_fonts::{self, Library};

pub struct State {
    library: Library,
    input: Entity<TextEntry>,
    task: Option<Task<()>>,
    notice: Option<String>,
    readable: bool,
    registered: std::collections::HashSet<String>,
    show_path_import: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn real_font_import_selection_and_restart_restore_use_managed_assets(
        cx: &mut gpui::TestAppContext,
    ) {
        let Some(source) = std::env::var_os("GLINT_TEST_FONT") else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let source_copy = dir.path().join("source.woff2");
        std::fs::copy(PathBuf::from(source), &source_copy).unwrap();
        let anchor = dir.path().join("sessions.json");
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(anchor.clone(), cx);
            host.page = crate::Page::Settings;
            host.provider_settings.section = provider_ui::Section::Appearance;
            host
        });
        window.simulate_resize(size(px(1400.), px(1000.)));
        host.update(window, |host, cx| {
            host.change_code_font(Some(source_copy.clone()), None, cx)
        });
        window.run_until_parked();
        let (id, family) = host.read_with(window, |host, _| {
            assert!(
                host.code_fonts.task.is_none(),
                "{:?}",
                host.code_fonts.notice
            );
            assert_eq!(
                host.code_fonts.library.fonts.len(),
                1,
                "{:?}",
                host.code_fonts.notice
            );
            let entry = &host.code_fonts.library.fonts[0];
            assert_eq!(gpui_glint::code_font::family().as_ref(), entry.family);
            (entry.id.clone(), entry.family.clone())
        });
        std::fs::remove_file(source_copy).unwrap();
        host.update(window, |host, cx| host.change_code_font(None, None, cx));
        window.run_until_parked();
        assert_eq!(gpui_glint::code_font::family().as_ref(), "Menlo");
        host.update(window, |host, cx| {
            host.change_code_font(None, Some(id.clone()), cx)
        });
        window.run_until_parked();
        assert_eq!(code_fonts::load(&anchor).unwrap().selected, Some(id));
        gpui_glint::code_font::set_family(None);
        let (restored, window) =
            window.add_window_view(|_, cx| AgentWorkspace::with_path(anchor, cx));
        window.run_until_parked();
        restored.read_with(window, |restored, _| {
            assert!(
                restored
                    .code_fonts
                    .notice
                    .as_deref()
                    .unwrap()
                    .contains("已应用")
            )
        });
        assert_eq!(gpui_glint::code_font::family().as_ref(), family);
        gpui_glint::code_font::set_family(None);
    }

    #[gpui::test]
    fn code_font_section_renders_clean_rows_and_toggles_path_import(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let anchor = dir.path().join("sessions.json");
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = AgentWorkspace::with_path(anchor.clone(), cx);
            host.page = crate::Page::Settings;
            host.provider_settings.section = provider_ui::Section::Appearance;
            host
        });
        window.simulate_resize(size(px(1400.), px(2000.)));
        window.run_until_parked();

        assert!(window.debug_bounds("code-font:default").is_some());
        assert!(window.debug_bounds("pick-code-font").is_some());
        assert!(window.debug_bounds("import-code-font").is_none());

        let toggle = window.debug_bounds("code-font-path-toggle").unwrap();
        window.simulate_click(toggle.center(), gpui::Modifiers::default());
        window.run_until_parked();

        host.read_with(window, |h, _| {
            assert!(
                h.code_fonts.show_path_import,
                "expected clicking code-font-path-toggle to expand path import"
            );
        });
        assert!(window.debug_bounds("import-code-font").is_some());
    }
}

impl State {
    pub fn new(anchor: &std::path::Path, cx: &mut Context<AgentWorkspace>) -> Self {
        let result = code_fonts::load(anchor);
        let readable = result.is_ok();
        let notice = result.as_ref().err().cloned();
        Self {
            library: result.unwrap_or_default(),
            input: cx.new(|cx| TextEntry::new(cx, "/path/to/font.ttf", "")),
            task: None,
            notice,
            readable,
            registered: Default::default(),
            show_path_import: false,
        }
    }
}

impl AgentWorkspace {
    pub(super) fn restore_code_font(&mut self, cx: &mut Context<Self>) {
        let selected = self.code_fonts.library.selected.clone();
        if selected.is_some() {
            self.change_code_font(None, selected, cx);
        }
    }

    fn pick_code_font(&mut self, cx: &mut Context<Self>) {
        if self.code_fonts.task.is_some() {
            return;
        }
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择代码字体（TTF / OTF / WOFF2）".into()),
        });
        self.code_fonts.task = Some(cx.spawn(async move |weak, cx| {
            let result = picker.await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.code_fonts.task.take() {
                    task.detach();
                }
                match result {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        this.change_code_font(Some(paths[0].clone()), None, cx)
                    }
                    Ok(Ok(_)) => {}
                    _ => this.code_fonts.notice = Some("无法打开字体选择器".into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn change_code_font(
        &mut self,
        source: Option<PathBuf>,
        selected: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.code_fonts.task.is_some() || !self.code_fonts.readable {
            return;
        }
        let anchor = self.path.clone();
        let library = self.code_fonts.library.clone();
        let work = cx.background_executor().spawn(async move {
            let (mut library, entry, bytes) = if let Some(source) = source {
                let (library, entry, bytes) = code_fonts::import(&anchor, &source, library)?;
                (library, Some(entry), bytes)
            } else if let Some(id) = selected {
                let entry = library
                    .fonts
                    .iter()
                    .find(|entry| entry.id == id)
                    .cloned()
                    .ok_or("历史字体不存在")?;
                let bytes = code_fonts::read_font(&anchor, &entry)?;
                (library, Some(entry), bytes)
            } else {
                (library, None, Vec::new())
            };
            library.selected = entry.as_ref().map(|entry| entry.id.clone());
            Ok::<_, String>((library, entry.map(|entry| entry.family), bytes))
        });
        self.code_fonts.notice = Some("正在读取并验证字体…".into());
        self.code_fonts.task = Some(cx.spawn(async move |weak, cx| {
            let result = async {
                let (library, family, bytes) = work.await?;
                if !bytes.is_empty() {
                    let id = library.selected.clone().unwrap();
                    weak.update(cx, |this, cx| {
                        if this.code_fonts.registered.contains(&id) {
                            return Ok(());
                        }
                        cx.text_system()
                            .add_fonts(vec![std::borrow::Cow::Owned(bytes)])
                            .map_err(|e| format!("字体引擎无法加载：{e}"))?;
                        this.code_fonts.registered.insert(id);
                        Ok::<_, String>(())
                    })
                    .map_err(|e| e.to_string())??;
                }
                let anchor = weak
                    .update(cx, |this, _| this.path.clone())
                    .map_err(|e| e.to_string())?;
                let persisted = library.clone();
                cx.background_executor()
                    .spawn(async move { code_fonts::save(&anchor, &persisted) })
                    .await?;
                Ok::<_, String>((library, family))
            }
            .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.code_fonts.task.take() {
                    task.detach();
                }
                match result {
                    Ok((library, family)) => {
                        this.code_fonts.library = library;
                        gpui_glint::code_font::set_family(family.as_deref());
                        this.code_fonts.notice =
                            Some("代码字体已应用，字体文件保存在软件数据目录中。".into());
                        cx.refresh_windows();
                    }
                    Err(error) => this.code_fonts.notice = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn code_font_settings(&self, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::ColorExt as _;
        use gpui_glint::components::{BadgeTone, CountBadge, InputField, RoundedCard, ToneBadge};

        let theme = self.theme(cx);
        let p = theme.palette();
        let dark = theme.is_dark();
        let busy = self.code_fonts.task.is_some() || !self.code_fonts.readable;
        let current_family = gpui_glint::code_font::family();
        let total_fonts = self.code_fonts.library.fonts.len() + 1;

        let mut fonts = div().flex().flex_col().gap_2();
        for (id, family, label) in
            std::iter::once((None, "Menlo".to_owned(), "系统默认".to_owned())).chain(
                self.code_fonts.library.fonts.iter().map(|entry| {
                    (
                        Some(entry.id.clone()),
                        entry.family.clone(),
                        entry.source_name.clone(),
                    )
                }),
            )
        {
            let selected = self.code_fonts.library.selected == id;
            let selector = format!("code-font:{}", id.as_deref().unwrap_or("default"));
            let click_id = id.clone();
            fonts = fonts.child(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .w_full()
                    .px_3()
                    .py_2p5()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(if selected {
                        rgb(p.accent).opacity(0.65)
                    } else {
                        rgb(p.border)
                    })
                    .when(selected, |el| el.bg(rgb(p.accent_tint)))
                    .when(!selected, |el| {
                        el.bg(if dark {
                            rgb(p.surface_subtle).opacity(0.28)
                        } else {
                            rgb(p.panel)
                        })
                        .when(!busy, |el| el.hover(|h| h.bg(rgb(p.surface_subtle))))
                    })
                    .when(!busy, |el| el.cursor_pointer())
                    .when(busy, |el| el.opacity(0.6))
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(if selected {
                        Icon::CheckCircle
                            .render(15.)
                            .text_color(rgb(p.accent))
                            .into_any_element()
                    } else {
                        div()
                            .w(px(15.))
                            .h(px(15.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .w(px(8.))
                                    .h(px(8.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(p.border)),
                            )
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text))
                                    .truncate()
                                    .child(family),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .truncate()
                                    .child(label),
                            ),
                    )
                    .when(selected, |row| {
                        row.child(
                            ToneBadge::new("使用中")
                                .tone(BadgeTone::Accent)
                                .theme(theme)
                                .render(),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !busy && !selected {
                            this.change_code_font(None, click_id.clone(), cx)
                        }
                    })),
            );
        }

        let outer_bg = if dark {
            if theme.uses_floating_islands() {
                p.surface
            } else {
                p.canvas
            }
        } else {
            p.surface
        };
        let preview = RoundedCard::new()
            .theme(theme)
            .radius(10.)
            .outer_bg(outer_bg)
            .border_color(p.border)
            .shrinkable()
            .child(
                div()
                    .w_full()
                    .px_3p5()
                    .py_2()
                    .bg(rgb(p.surface_subtle))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(Icon::Code.render(12.5))
                    .child(div().flex_1().child("字体预览"))
                    .child(
                        div()
                            .max_w(px(180.))
                            .font_family(current_family.clone())
                            .truncate()
                            .child(current_family.clone()),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .px_4()
                    .py_3p5()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .font_family(current_family)
                    .text_size(px(12.5))
                    .line_height(px(21.))
                    .children(
                        [
                            ("1", "fn main() {"),
                            ("2", "    println!(\"Hello, Glint!\");"),
                            ("3", "}"),
                        ]
                        .into_iter()
                        .map(|(number, code)| {
                            div()
                                .flex()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(14.))
                                        .flex_shrink_0()
                                        .text_color(rgb(p.text_muted))
                                        .child(number),
                                )
                                .child(div().min_w_0().child(code))
                        }),
                    )
                    .child(
                        div()
                            .mt_2p5()
                            .pt_2p5()
                            .border_t_1()
                            .border_color(rgb(p.border))
                            .text_size(px(11.5))
                            .text_color(rgb(p.text_muted))
                            .child("0O  1lI  {} []  => !=  0123456789"),
                    ),
            );

        let mut card = self
            .overview_card(cx)
            .child(
                div()
                    .py_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child("当前字体")
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child("用于 Diff、代码卡片、文件预览与代码片段（TTF / OTF / WOFF2）。"),
                            ),
                    )
                    .child(
                        Button::new(if self.code_fonts.task.is_some() {
                            "正在处理…"
                        } else {
                            "导入字体…"
                        })
                        .icon(Icon::Plus)
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(theme)
                        .when(busy, |b| b.disabled())
                        .render()
                        .debug_selector(|| "pick-code-font".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !busy {
                                this.pick_code_font(cx);
                            }
                        })),
                    ),
            )
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(
                div()
                    .py_4()
                    .flex()
                    .items_stretch()
                    .gap_4()
                    .child(
                        div()
                            .w(px(260.))
                            .flex_shrink_0()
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
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text_muted))
                                            .child("可用字体"),
                                    )
                                    .child(
                                        CountBadge::new(total_fonts.to_string())
                                            .theme(theme)
                                            .render(),
                                    ),
                            )
                            .child(fonts),
                    )
                    .child(div().flex_1().min_w_0().flex().flex_col().child(preview)),
            )
            .child(div().border_t_1().border_color(rgb(p.border)))
            .child(
                div()
                    .id("code-font-path-toggle")
                    .debug_selector(|| "code-font-path-toggle".into())
                    .py_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .cursor_pointer()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(Icon::disclosure(11.5, self.code_fonts.show_path_import))
                            .child("通过文件路径导入"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("支持 TTF / OTF / WOFF2 · 保存在本机"),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.code_fonts.show_path_import = !this.code_fonts.show_path_import;
                        cx.notify();
                    })),
            )
            .when(self.code_fonts.show_path_import, |card| {
                card.child(
                    div()
                        .pb_4()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_family(gpui_glint::code_font::family())
                                .child(
                                    InputField::new("")
                                        .control(self.code_fonts.input.clone())
                                        .theme(theme)
                                        .render()
                                        .w_full(),
                                ),
                        )
                        .child(
                            Button::new("导入并使用")
                                .kind(ButtonKind::Glass)
                                .size(ButtonSize::Small)
                                .theme(theme)
                                .when(busy, |b| b.disabled())
                                .render()
                                .debug_selector(|| "import-code-font".into())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if busy {
                                        return;
                                    }
                                    let path = this
                                        .code_fonts
                                        .input
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .trim_matches('"')
                                        .to_owned();
                                    if path.is_empty() {
                                        this.code_fonts.notice = Some(
                                            "请粘贴字体文件路径，或点击“导入字体…”".into(),
                                        );
                                        cx.notify();
                                        return;
                                    }
                                    this.change_code_font(Some(PathBuf::from(path)), None, cx);
                                })),
                        ),
                )
            });

        if let Some(notice) = &self.code_fonts.notice {
            card = card
                .child(div().border_t_1().border_color(rgb(p.border)))
                .child(
                    div()
                        .py_3()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child(notice.clone()),
                );
        }

        card
    }
}
