use super::*;

impl CodeCard {
    pub(super) fn viewport_horizontal_scrollbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        self.viewport_scrollbar(false, cx)
    }

    pub(super) fn viewport_scrollbar(&self, vertical: bool, cx: &mut Context<Self>) -> gpui::Div {
        let entity = cx.entity();
        let scroll = if vertical {
            if self.soft_wrap {
                self.scroll_y.clone()
            } else {
                self.viewport_scroll.0.borrow().base_handle.clone()
            }
        } else {
            self.scroll.clone()
        };
        let drag = if vertical {
            self.vertical_scrollbar_drag.clone()
        } else {
            self.scrollbar_drag.clone()
        };
        let theme = self.effective_theme(cx);
        let dark = theme.is_dark();
        let jetbrains_dark = theme == crate::theme::ThemePreset::JetBrainsDark;
        div()
            .when(vertical, |rail| rail.w(px(12.)).h_full())
            .when(!vertical, |rail| rail.h(px(12.)).w_full())
            .flex_shrink_0()
            .debug_selector(move || {
                if vertical {
                    "code-card-vertical-scrollbar"
                } else {
                    "code-card-horizontal-scrollbar"
                }
                .into()
            })
            .child(
                gpui::canvas(
                    move |bounds, window, cx| {
                        let maximum = if vertical {
                            scroll.max_offset().y
                        } else {
                            let card = entity.read(cx);
                            card.viewport_cache.as_ref().map_or(px(0.), |cache| {
                                let gutter = viewport_gutter_width(cache.ranges.len())
                                    + if card.json_folding && card.is_foldable() {
                                        px(16.)
                                    } else {
                                        px(0.)
                                    };
                                (cache.width + gutter + px(26.) - bounds.size.width).max(px(0.))
                            })
                        };
                        let extent = if vertical {
                            bounds.size.height
                        } else {
                            bounds.size.width
                        };
                        if maximum <= px(0.) || extent <= px(4.) {
                            return None;
                        }
                        let track = bounds.inset(px(2.));
                        let length = if vertical {
                            track.size.height
                        } else {
                            track.size.width
                        };
                        let width = (length * (extent / (extent + maximum)))
                            .max(px(24.))
                            .min(length);
                        let travel = length - width;
                        let offset = if vertical {
                            scroll.offset().y
                        } else {
                            scroll.offset().x
                        };
                        let position = travel * (-offset / maximum).clamp(0., 1.);
                        let thumb = if vertical {
                            Bounds::new(
                                point(bounds.left() + px(3.), track.top() + position),
                                size(px(6.), width),
                            )
                        } else {
                            Bounds::new(
                                point(track.left() + position, bounds.top() + px(3.)),
                                size(width, px(6.)),
                            )
                        };
                        let hitbox = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);
                        let mut ruler_ticks: Vec<(f32, u8)> = Vec::new();
                        if vertical && active_editor_settings(cx).overview_ruler {
                            let card = entity.read(cx);
                            let total_len = card.content.len().max(1) as f32;
                            if let Some((content, _, matches)) = &card.occurrence_cache
                                && content == &card.content
                            {
                                let mut last_bucket: Option<i32> = None;
                                for r in matches.iter() {
                                    let ratio = (r.start as f32 / total_len).clamp(0., 1.);
                                    let bucket = (ratio * f32::from(track.size.height) / 3.0) as i32;
                                    if last_bucket != Some(bucket) {
                                        last_bucket = Some(bucket);
                                        ruler_ticks.push((ratio, 0));
                                    }
                                }
                            }
                            if let Some((content, query, matches)) = &card.search_cache
                                && content == &card.content
                                && query == &card.search_query
                                && !query.is_empty()
                            {
                                let mut last_bucket: Option<i32> = None;
                                for r in matches.iter() {
                                    let ratio = (r.start as f32 / total_len).clamp(0., 1.);
                                    let bucket = (ratio * f32::from(track.size.height) / 3.0) as i32;
                                    if last_bucket != Some(bucket) {
                                        last_bucket = Some(bucket);
                                        ruler_ticks.push((ratio, 1));
                                    }
                                }
                            }
                            if let Some((content, diags)) = &card.diagnostics
                                && content == &card.content
                            {
                                let mut last_bucket: Option<i32> = None;
                                for diag in diags.iter() {
                                    let ratio = (diag.range.start as f32 / total_len).clamp(0., 1.);
                                    let bucket = (ratio * f32::from(track.size.height) / 3.0) as i32;
                                    let kind = match diag.severity {
                                        CodeDiagnosticSeverity::Error => 2,
                                        CodeDiagnosticSeverity::Warning => 3,
                                        CodeDiagnosticSeverity::Info => 0,
                                    };
                                    if last_bucket != Some(bucket) || kind == 2 {
                                        last_bucket = Some(bucket);
                                        ruler_ticks.push((ratio, kind));
                                    }
                                }
                            }
                        }
                        Some((hitbox, thumb, track, maximum, travel, scroll.clone(), ruler_ticks))
                    },
                    move |_, geometry, window, _| {
                        let Some((hitbox, thumb, track, maximum, travel, scroll, ruler_ticks)) =
                            geometry
                        else {
                            return;
                        };
                        for (ratio, kind) in ruler_ticks {
                            let y = track.top() + track.size.height * ratio;
                            let color = match kind {
                                2 => rgba(if dark { 0xf87171ee } else { 0xdc2626ee }),
                                3 => rgba(if dark { 0xfbbf24dd } else { 0xd97706dd }),
                                1 => rgba(if dark { 0xfbbf24cc } else { 0xd97706cc }),
                                _ => rgba(if dark { 0x60a5fabb } else { 0x2563ebaa }),
                            };
                            window.paint_quad(gpui::fill(
                                Bounds::new(point(track.left() + px(1.), y), size(px(6.), px(2.))),
                                color,
                            ));
                        }
                        window.paint_quad(gpui::quad(
                            thumb,
                            px(3.),
                            rgba(if jetbrains_dark {
                                0xffffff28
                            } else if dark {
                                0xffffff55
                            } else {
                                0x00000044
                            }),
                            px(0.),
                            rgba(0),
                            Default::default(),
                        ));
                        window.set_cursor_style(gpui::CursorStyle::Arrow, &hitbox);
                        let down_scroll = scroll.clone();
                        let down_drag = drag.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Bubble
                                || event.button != MouseButton::Left
                                || !hitbox.is_hovered(window)
                            {
                                return;
                            }
                            cx.stop_propagation();
                            window.prevent_default();
                            let grab = if thumb.contains(&event.position) {
                                if vertical {
                                    event.position.y - thumb.top()
                                } else {
                                    event.position.x - thumb.left()
                                }
                            } else {
                                if vertical {
                                    thumb.size.height / 2.
                                } else {
                                    thumb.size.width / 2.
                                }
                            };
                            down_drag.set(Some(grab));
                            Self::set_scrollbar_position(
                                &down_scroll,
                                if vertical {
                                    event.position.y - grab - track.top()
                                } else {
                                    event.position.x - grab - track.left()
                                },
                                travel,
                                maximum,
                                vertical,
                            );
                            window.refresh();
                        });
                        let move_scroll = scroll.clone();
                        let move_drag = drag.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != gpui::DispatchPhase::Capture {
                                return;
                            }
                            if let Some(grab) = move_drag.get() {
                                if !event.dragging() {
                                    move_drag.set(None);
                                } else {
                                    Self::set_scrollbar_position(
                                        &move_scroll,
                                        if vertical {
                                            event.position.y - grab - track.top()
                                        } else {
                                            event.position.x - grab - track.left()
                                        },
                                        travel,
                                        maximum,
                                        vertical,
                                    );
                                    cx.stop_propagation();
                                }
                                window.refresh();
                            }
                        });
                        let up_drag = drag.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == gpui::DispatchPhase::Capture
                                && event.button == MouseButton::Left
                                && up_drag.take().is_some()
                            {
                                cx.stop_propagation();
                                window.refresh();
                            }
                        });
                    },
                )
                .size_full(),
            )
    }

    pub(super) fn set_scrollbar_position(
        scroll: &ScrollHandle,
        position: Pixels,
        travel: Pixels,
        maximum: Pixels,
        vertical: bool,
    ) {
        let ratio = if travel > px(0.) {
            (position / travel).clamp(0., 1.)
        } else {
            0.
        };
        let offset = scroll.offset();
        scroll.set_offset(if vertical {
            point(offset.x, -maximum * ratio)
        } else {
            point(-maximum * ratio, offset.y)
        });
    }

    /// Returns true when the viewport used the wheel delta itself, so the
    /// caller can keep the conversation from scrolling at the same time.
    pub(super) fn viewport_wheel(
        &mut self,
        event: &gpui::ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.activate_window(window, cx);
        let delta = event.delta.pixel_delta(px(LINE_HEIGHT));
        if event.modifiers.shift {
            if self.soft_wrap {
                return false;
            }
            let (width, gutter_width) =
                self.viewport_cache
                    .as_ref()
                    .map_or((px(0.), px(42.)), |cache| {
                        (
                            cache.width,
                            viewport_gutter_width(cache.ranges.len())
                                + if self.json_folding && self.is_foldable() {
                                    px(16.)
                                } else {
                                    px(0.)
                                },
                        )
                    });
            let bounds = self.viewport_scroll.0.borrow().base_handle.bounds();
            let max = (width + gutter_width + px(26.) - bounds.size.width).max(px(0.));
            let offset = self.scroll.offset();
            let horizontal = if event.modifiers.shift && delta.x == px(0.) {
                delta.y
            } else {
                delta.x
            };
            let next = (offset.x + horizontal).clamp(-max, px(0.));
            self.scroll.set_offset(point(next, px(0.)));
            if next != offset.x {
                cx.notify();
            }
            // Shift+wheel is horizontal intent for this card; never let it turn
            // into a vertical conversation scroll.
            true
        } else {
            let handle = if self.soft_wrap {
                self.scroll_y.clone()
            } else {
                self.viewport_scroll.0.borrow().base_handle.clone()
            };
            let offset = handle.offset();
            let next = (offset.y + delta.y).clamp(-handle.max_offset().y, px(0.));
            if next != offset.y {
                handle.set_offset(point(offset.x, next));
                cx.notify();
                true
            } else {
                false
            }
        }
    }
}
