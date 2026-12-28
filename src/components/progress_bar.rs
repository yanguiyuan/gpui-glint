use crate::theme::ThemePreset;
use gpui::{
    Animation, AnimationExt, App, ElementId, IntoElement, ParentElement, RenderOnce, Styled,
    Window, div, px, relative, rgb,
};
use std::time::Duration;

/// A full-width activity indicator for operations without measurable progress.
/// Keep the animation ID stable while the operation is running.
#[derive(IntoElement)]
pub struct IndeterminateProgressBar {
    id: ElementId,
    theme: Option<ThemePreset>,
}

impl IndeterminateProgressBar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            theme: None,
        }
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }
}

// The segment stretches as it accelerates and contracts near each end.
fn segment(phase: f32) -> (f32, f32) {
    let angle = phase * std::f32::consts::TAU;
    let width = 0.20 + 0.18 * angle.sin().powi(2);
    let left = (1. - width) * (1. - angle.cos()) * 0.5;
    (left, width)
}

impl RenderOnce for IndeterminateProgressBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = crate::theme::resolve_theme(self.theme, cx).tokens();
        div()
            .relative()
            .w_full()
            .min_w_0()
            .h(px(4.))
            .flex_shrink_0()
            .rounded_full()
            .bg(rgb(tokens.accent_tint))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .rounded_full()
                    .bg(rgb(tokens.accent))
                    .with_animation(
                        self.id,
                        Animation::new(Duration::from_millis(1900)).repeat(),
                        |bar, phase| {
                            let (left, width) = segment(phase);
                            bar.left(relative(left)).w(relative(width))
                        },
                    ),
            )
    }
}

#[test]
fn progress_segment_stays_visible_and_loops_smoothly() {
    for i in 0..=100 {
        let (left, width) = segment(i as f32 / 100.);
        assert!(left >= 0. && width >= 0.2 && left + width <= 1.);
    }
    assert_eq!(segment(0.), segment(1.));
    assert!(segment(0.5).0 > segment(0.25).0);
    assert!(segment(0.25).1 > segment(0.).1);
}
