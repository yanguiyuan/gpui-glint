use super::*;

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = TerminalColors::for_theme(self.theme);
        let context_menu = self.context_menu_view(window, cx);
        let input = cx.entity();
        let paint = input.clone();
        let focus = self.focus.clone();
        div()
            .id("project-terminal-input")
            .debug_selector(|| "project-terminal-input".into())
            .size_full()
            .min_h_0()
            .p(px(8.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(colors.background))
            .when(!self.hover_cells.is_empty(), |d| {
                d.cursor(gpui::CursorStyle::PointingHand)
            })
            .key_context("ProjectTerminal")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::copy_or_interrupt))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    if event.modifiers.shift
                        || event.modifiers.control
                        || event.modifiers.platform
                    {
                        this.reveal_output_path(event.position, cx);
                        cx.stop_propagation();
                        return;
                    }
                    this.clear_path_hover();
                    this.dragging = true;
                    let point = this.grid_point(event.position);
                    let selection_type = match event.click_count {
                        0 | 1 => SelectionType::Simple,
                        2 => SelectionType::Semantic,
                        _ => SelectionType::Lines,
                    };
                    if let Some(session) = &this.session {
                        session.term.lock().selection =
                            Some(Selection::new(selection_type, point, Side::Left));
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.open_context_menu(event.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if this.dragging {
                    let point = this.grid_point(event.position);
                    if let Some(session) = &this.session {
                        if let Some(selection) = &mut session.term.lock().selection {
                            selection.update(point, Side::Right);
                        }
                    }
                    cx.notify();
                } else {
                    this.update_path_hover(event.position, cx);
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && this.hover_point.is_some() {
                    this.clear_path_hover();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| {
                this.clear_path_hover();
                if let Some(session) = &this.session {
                    let delta = event.delta.pixel_delta(px(CELL_H));
                    session.term.lock().scroll_display(Scroll::Delta(
                        (f32::from(delta.y) / CELL_H).round() as i32,
                    ));
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .when_some(self.error.clone(), |view, error| {
                view.child(div().p_3().text_color(rgb(colors.ansi[1])).child(error))
            })
            .when(self.session.is_none() && self.error.is_none(), |view| {
                view.child(
                    div()
                        .p_3()
                        .text_color(rgb(colors.foreground))
                        .child("正在启动终端…"),
                )
            })
            .child(
                gpui::canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, input.clone()),
                            cx,
                        );
                        paint.update(cx, |this, cx| this.paint(bounds, window, cx));
                    },
                )
                .w_full()
                .flex_1()
                .min_h_0(),
            )
            .children(context_menu)
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        *actual = Some(range.clone());
        Some(String::from_utf16_lossy(
            &self
                .preedit
                .encode_utf16()
                .skip(range.start)
                .take(range.len())
                .collect::<Vec<_>>(),
        ))
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.preedit.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.preedit.is_empty()).then(|| 0..self.preedit.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit.clear();
        if let Some(session) = &self.session {
            self.command_output = text.contains(['\r', '\n']);
            if self.command_output {
                cx.emit(WorkspaceActivity);
            }
            session.input(text.as_bytes().to_vec());
        }
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit = text.into();
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: gpui::Bounds<gpui::Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        let caret = self
            .session
            .as_ref()
            .map(|s| s.term.lock().grid().cursor.point)
            .unwrap_or_default();
        Some(gpui::Bounds::new(
            point(
                bounds.left() + px(caret.column.0 as f32 * self.cell_width),
                bounds.top() + px(caret.line.0.max(0) as f32 * CELL_H),
            ),
            size(px(self.cell_width), px(CELL_H)),
        ))
    }
    fn character_index_for_point(
        &mut self,
        _: gpui::Point<gpui::Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }
}
