use gpui::{
    AppContext, Context, Entity, ObjectFit, Render, ScrollHandle, StyledImage, Task, Window, div,
    img, prelude::*, px, rgb,
};

use super::ImageStream;
use crate::{
    apple::raster::{self, Pdf, Raster, Source},
    theme::ThemePreset,
};

pub(super) struct PhotoPreview {
    source: Source,
    raster: Option<Raster>,
    task: Option<Task<()>>,
    requested: u32,
    failed: bool,
    zoom: f32,
    scroll: ScrollHandle,
    theme: Option<ThemePreset>,
}

impl PhotoPreview {
    pub fn new(source: Source, theme: Option<ThemePreset>, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this: &mut Self, cx| {
            if let Some(image) = this.raster.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            source,
            raster: None,
            task: None,
            requested: 0,
            failed: false,
            zoom: 1.,
            scroll: ScrollHandle::new(),
            theme,
        }
    }

    pub fn theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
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

    fn request(&mut self, edge: u32, cx: &mut Context<Self>) {
        if self.requested == edge || edge == 0 {
            return;
        }
        self.requested = edge;
        if self.task.is_none() {
            self.decode(edge, cx);
        }
    }

    fn decode(&mut self, edge: u32, cx: &mut Context<Self>) {
        let source = self.source.clone();
        self.task = Some(cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { raster::decode_photo(&source, edge) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(task) = this.task.take() {
                    task.detach();
                }
                if this.requested == edge || this.raster.is_none() {
                    this.failed = result.is_none() && this.requested == edge;
                    if let Some(image) = result
                        && let Some(old) = this.raster.replace(image)
                    {
                        cx.drop_image(old, None);
                    }
                }
                if this.requested != edge {
                    this.decode(this.requested, cx);
                }
                cx.notify();
            });
        }));
    }
}

impl Render for PhotoPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let measured = self.scroll.clone();
        let view = cx.entity();
        let zoom = self.zoom;
        let bounds = self.scroll.bounds();
        let size = gpui::size(
            bounds.size.width * self.zoom,
            bounds.size.height * self.zoom,
        );
        let label = if self.failed {
            "无法解码图片"
        } else {
            "正在解码图片…"
        };
        let stage = div()
            .on_children_prepainted(move |_, window, cx| {
                let size = measured.bounds().size;
                let edge = physical_edge(
                    f32::from(size.width.max(size.height)) * zoom,
                    window.scale_factor(),
                );
                let id = view.clone();
                cx.defer(move |cx| {
                    id.update(cx, |this, cx| {
                        if this.zoom == zoom {
                            this.request(edge, cx);
                        }
                    })
                });
            })
            .id("apple-photo-stage")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w(size.width)
                    .h(size.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(self.raster.clone(), |stage, raster| {
                        stage.child(img(raster).size_full().object_fit(ObjectFit::Contain))
                    })
                    .when(self.raster.is_none(), |stage| stage.child(label)),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(zoom_controls(
                self.zoom,
                theme,
                cx.listener(|this, step, _, cx| {
                    this.zoom = change_zoom(this.zoom, *step);
                    cx.notify();
                }),
            ))
            .child(stage)
    }
}

pub(super) struct PdfPreview {
    stream: Entity<ImageStream>,
    theme: Option<ThemePreset>,
    zoom: f32,
    status: Option<String>,
    _load: Task<()>,
}

impl PdfPreview {
    pub fn new(source: Source, theme: Option<ThemePreset>, cx: &mut Context<Self>) -> Self {
        let stream = cx.new(|cx| {
            let mut stream = ImageStream::new(cx);
            if let Some(theme) = theme {
                stream.set_theme(theme, cx);
            }
            stream
        });
        let task = cx.spawn(async move |weak, cx| {
            let result = Pdf::open(source).await;
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(document) => {
                        this.status = None;
                        this.stream
                            .update(cx, |stream, cx| stream.set_pdf(document, cx));
                    }
                    Err(error) => this.status = Some(error),
                }
                cx.notify();
            });
        });
        Self {
            stream,
            theme,
            zoom: 1.,
            status: Some("正在打开 PDF…".into()),
            _load: task,
        }
    }

    pub fn theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            self.stream
                .update(cx, |stream, cx| stream.set_theme(theme, cx));
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            self.stream.update(cx, |stream, cx| stream.clear_theme(cx));
            cx.notify();
        }
    }
}

impl Render for PdfPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(self.status.clone(), |root, status| {
                root.child(div().p_4().child(status))
            })
            .when(self.status.is_none(), |root| {
                root.child(zoom_controls(
                    self.zoom,
                    theme,
                    cx.listener(|this, step, _, cx| {
                        this.zoom = change_zoom(this.zoom, *step);
                        this.stream
                            .update(cx, |stream, cx| stream.set_pdf_zoom(this.zoom, cx));
                        cx.notify();
                    }),
                ))
                .child(div().flex_1().min_h_0().child(self.stream.clone()))
            })
    }
}

fn change_zoom(current: f32, step: i32) -> f32 {
    if step == 0 {
        1.
    } else {
        (current + step as f32 * 0.25).clamp(0.5, 3.)
    }
}

pub(super) fn physical_edge(points: f32, scale: f32) -> u32 {
    if points <= 0. || !points.is_finite() {
        return 0;
    }
    // Quantize requests so live resize doesn't trigger a decode for every pixel.
    (((points * scale).ceil() as u32).div_ceil(128) * 128).clamp(128, raster::MAX_EDGE)
}

fn zoom_controls(
    zoom: f32,
    theme: ThemePreset,
    change: impl Fn(&i32, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Div {
    let change = std::rc::Rc::new(change);
    let palette = theme.palette();
    div()
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(30.))
        .flex_shrink_0()
        .text_color(rgb(palette.text))
        .children(
            [
                (-1, "−".to_owned()),
                (0, format!("{:.0}%", zoom * 100.)),
                (1, "+".to_owned()),
            ]
            .into_iter()
            .map(move |(step, label)| {
                let change = change.clone();
                div()
                    .id(("media-zoom", (step + 1) as usize))
                    .px_2()
                    .rounded(px(4.))
                    .hover(move |style| style.bg(rgb(palette.surface_subtle)))
                    .cursor_pointer()
                    .child(label)
                    .on_click(move |_, window, cx| change(&step, window, cx))
            }),
        )
}
