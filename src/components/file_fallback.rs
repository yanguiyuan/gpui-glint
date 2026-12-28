//! Shared large/binary file prompt. Hosts supply a bounded range reader.
use super::{Button, ButtonKind, ButtonShadow, CodeCard, Icon};
use crate::theme::ThemePreset;
use gpui::{App, ColorExt, Context, Entity, Window, div, prelude::*, px, rgb};
use std::{path::PathBuf, sync::Arc};

type Reader = Arc<dyn Fn(u64, usize) -> Result<Vec<u8>, String> + Send + Sync>;

pub struct FileFallback {
    theme: Option<ThemePreset>,
    path: PathBuf,
    size: u64,
    binary: bool,
    reader: Reader,
    open_diff: Option<Box<dyn Fn(&mut App)>>,
    page: Option<(bool, u64, Entity<CodeCard>)>,
    loading: bool,
    error: Option<String>,
}

fn format_page(bytes: &[u8], offset: u64, hex: bool) -> String {
    if !hex {
        return String::from_utf8_lossy(bytes).replace('\0', "␀");
    }
    use std::fmt::Write;
    let mut text = String::new();
    for (i, row) in bytes.chunks(16).enumerate() {
        let _ = write!(text, "{:08X}  ", offset + i as u64 * 16);
        for b in row {
            let _ = write!(text, "{b:02X} ");
        }
        text.push_str(&"   ".repeat(16 - row.len()));
        text.push(' ');
        text.extend(row.iter().map(|&b| {
            if b.is_ascii_graphic() || b == 32 {
                b as char
            } else {
                '.'
            }
        }));
        text.push('\n');
    }
    text
}

impl FileFallback {
    pub fn new(
        path: PathBuf,
        size: u64,
        binary: bool,
        reader: impl Fn(u64, usize) -> Result<Vec<u8>, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            path,
            size,
            binary,
            reader: Arc::new(reader),
            theme: None,
            open_diff: None,
            page: None,
            loading: false,
            error: None,
        }
    }
    pub fn on_text(mut self, f: impl Fn(&mut App) + 'static) -> Self {
        self.open_diff = Some(Box::new(f));
        self
    }
    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            if let Some((_, _, card)) = &self.page {
                card.update(cx, |card, cx| card.set_theme(theme, cx));
            }
            cx.notify();
        }
    }
    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            if let Some((_, _, card)) = &self.page {
                card.update(cx, |card, cx| card.clear_theme(cx));
            }
            cx.notify();
        }
    }
    fn read(&mut self, hex: bool, offset: u64, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.error = None;
        let reader = self.reader.clone();
        let work = cx.background_executor().spawn(async move {
            let len = page_size(hex);
            // Include the neighbouring bytes so UTF-8 at a page boundary is shown once.
            let start = if hex {
                offset
            } else {
                offset.saturating_sub(3)
            };
            let bytes = reader(start, len + if hex { 0 } else { 6 })?;
            let mut first = ((offset - start) as usize).min(bytes.len());
            let mut end = (first + len).min(bytes.len());
            if !hex {
                for boundary in [&mut first, &mut end] {
                    for back in 1..=3.min(*boundary) {
                        let i = *boundary - back;
                        if let Some(c) = bytes[i..]
                            .utf8_chunks()
                            .next()
                            .and_then(|s| s.valid().chars().next())
                            && c.len_utf8() > back
                        {
                            *boundary = i;
                            break;
                        }
                    }
                }
            }
            Ok::<_, String>(format_page(&bytes[first..end], offset, hex))
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(text) => {
                        let override_theme = this.theme;
                        let card = cx.new(|cx| {
                            let card = CodeCard::new(cx, "text", text)
                                .read_only(true)
                                .show_header(false)
                                .viewport()
                                .soft_wrap(!hex);
                            if let Some(theme) = override_theme {
                                card.theme(theme)
                            } else {
                                card
                            }
                        });
                        this.page = Some((hex, offset, card));
                    }
                    Err(error) => {
                        this.page = None;
                        this.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
fn page_size(hex: bool) -> usize {
    if hex { 32 * 1024 } else { 256 * 1024 }
}

impl Render for FileFallback {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let button = |label| {
            Button::new(label)
                .theme(theme)
                .kind(ButtonKind::Gray)
                .render()
        };
        let body = div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .text_size(px(13.))
            .text_color(rgb(p.text_muted));
        if let Some((hex, offset, card)) = self.page.clone() {
            let step = page_size(hex) as u64;
            return body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap_2()
                        .p_2()
                        .child(button("返回").on_click(cx.listener(|this, _, _, cx| {
                            if !this.loading {
                                this.page = None;
                                cx.notify();
                            }
                        })))
                        .when(offset > 0, |bar| {
                            bar.child(button("上一页").on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.read(hex, offset.saturating_sub(step), cx)
                                },
                            )))
                        })
                        .child(format!(
                            "{} / {}",
                            offset / step + 1,
                            self.size.div_ceil(step).max(1)
                        ))
                        .when(offset + step < self.size, |bar| {
                            bar.child(button("下一页").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.read(hex, offset + step, cx)
                                }),
                            ))
                        })
                        .when(self.loading, |bar| bar.child("读取中…")),
                )
                .child(card)
                .into_any_element();
        }
        let reason = if self.binary {
            "二进制文件或不支持的文本编码"
        } else {
            "文件超过 2 MB"
        };
        let size = if self.size >= 1024 * 1024 {
            format!("{:.1} MB", self.size as f64 / 1048576.)
        } else {
            format!("{} B", self.size)
        };
        body.id("file-fallback")
            .overflow_y_scroll()
            .child(
                div()
                    .my_auto()
                    .flex_shrink_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .p_4()
                    .child(
                        Icon::File
                            .render(44.)
                            .text_color(rgb(p.text_muted).opacity(0.65)),
                    )
                    .child(
                        div()
                            .text_center()
                            .child(format!("{reason}（{size}），无法显示预览")),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap_2()
                            .child(
                                Button::new("以十六进制打开")
                                    .theme(theme)
                                    .shadow(ButtonShadow::Flat)
                                    .render()
                                    .min_w(px(122.))
                                    .debug_selector(|| "preview-hex".into())
                                    .on_click(cx.listener(|this, _, _, cx| this.read(true, 0, cx))),
                            )
                            .child(
                                button("以文本打开")
                                    .min_w(px(96.))
                                    .debug_selector(|| "load-file-diff-manually".into())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(open) = &this.open_diff {
                                            open(cx)
                                        } else {
                                            this.read(false, 0, cx)
                                        }
                                    })),
                            )
                            .child(
                                button("用默认应用打开")
                                    .min_w(px(122.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.path.is_file() {
                                            cx.open_with_system(&this.path);
                                        } else {
                                            this.error = Some("工作区中没有此文件".into());
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                button(crate::desktop::reveal_in_file_manager_label())
                                .min_w(px(109.))
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if let Some(path) =
                                            this.path.ancestors().find(|path| path.exists())
                                        {
                                            cx.reveal_path(path);
                                        }
                                    },
                                )),
                            ),
                    )
                    .when(self.loading, |body| body.child("读取中…"))
                    .children(self.error.clone()),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn preview_hex_and_text_pages_preserve_offsets(cx: &mut gpui::TestAppContext) {
        let step = page_size(false);
        let mut data = vec![b'x'; step - 1];
        data.extend_from_slice("你好".as_bytes());
        let (view, window) = cx.add_window_view(|_, _| {
            FileFallback::new(
                "sample".into(),
                data.len() as u64,
                false,
                move |start, len| {
                    let start = start as usize;
                    Ok(data[start..(start + len).min(data.len())].to_vec())
                },
            )
        });
        window.run_until_parked();
        let hex = window.debug_bounds("preview-hex").unwrap();
        let text = window.debug_bounds("load-file-diff-manually").unwrap();
        assert!(hex.right() <= text.left());
        window.simulate_resize(gpui::size(px(220.), px(360.)));
        window.run_until_parked();
        let hex = window.debug_bounds("preview-hex").unwrap();
        let text = window.debug_bounds("load-file-diff-manually").unwrap();
        assert!(hex.bottom() <= text.top(), "{hex:?} {text:?}");
        assert!(hex.left() >= px(0.) && text.right() <= px(220.));
        window.simulate_click(hex.center(), gpui::Modifiers::default());
        window.run_until_parked();
        view.read_with(window, |view, cx| {
            assert!(
                view.page
                    .as_ref()
                    .unwrap()
                    .2
                    .read(cx)
                    .content()
                    .starts_with("00000000  78 78")
            )
        });
        for offset in [0, step] {
            view.update(window, |view, cx| view.read(false, offset as u64, cx));
            window.run_until_parked();
            view.read_with(window, |view, cx| {
                let text = view.page.as_ref().unwrap().2.read(cx).content();
                if offset == 0 {
                    assert_eq!(text.len(), step - 1);
                } else {
                    assert_eq!(text, "你好");
                }
            });
        }
    }
}
