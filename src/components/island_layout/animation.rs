//! Animation configuration, easing helpers, and internal transition state for [`super::IslandLayout`].

use super::actions::PanelSlot;
use std::time::Duration;

/// Easing curve used for dock, panel-switch, and overlay animations in [`super::IslandLayout`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanelEasing {
    EaseOutCubic,
    #[default]
    EaseOutQuint,
    Linear,
}

impl PanelEasing {
    pub fn eval(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Self::EaseOutQuint => 1.0 - (1.0 - t).powi(5),
            Self::Linear => t,
        }
    }

    pub fn build_animation(self, duration: Duration) -> gpui::Animation {
        let easing = self;
        gpui::Animation::new(duration).with_easing(move |t| easing.eval(t))
    }
}

/// Centralized timing and behavior configuration for all [`super::IslandLayout`] animations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IslandAnimationConfig {
    pub enabled: bool,
    pub respect_reduce_motion: bool,
    pub dock_open_duration: Duration,
    pub dock_close_duration: Duration,
    pub panel_switch_duration: Duration,
    pub overlay_enter_duration: Duration,
    pub overlay_exit_duration: Duration,
    pub easing: PanelEasing,
}

impl Default for IslandAnimationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            respect_reduce_motion: true,
            dock_open_duration: Duration::from_millis(180),
            dock_close_duration: Duration::from_millis(150),
            panel_switch_duration: Duration::from_millis(120),
            overlay_enter_duration: Duration::from_millis(170),
            overlay_exit_duration: Duration::from_millis(130),
            easing: PanelEasing::EaseOutQuint,
        }
    }
}

impl IslandAnimationConfig {
    /// Returns a configuration with all animations disabled.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::default()
        }
    }

    /// Returns a faster preset suitable for dense power-user workflows.
    pub fn snappy() -> Self {
        Self {
            dock_open_duration: Duration::from_millis(120),
            dock_close_duration: Duration::from_millis(100),
            panel_switch_duration: Duration::from_millis(80),
            overlay_enter_duration: Duration::from_millis(110),
            overlay_exit_duration: Duration::from_millis(90),
            easing: PanelEasing::EaseOutCubic,
            ..Self::default()
        }
    }

    /// Returns a slightly softer preset with longer transitions.
    pub fn gentle() -> Self {
        Self {
            dock_open_duration: Duration::from_millis(240),
            dock_close_duration: Duration::from_millis(200),
            panel_switch_duration: Duration::from_millis(160),
            overlay_enter_duration: Duration::from_millis(220),
            overlay_exit_duration: Duration::from_millis(170),
            easing: PanelEasing::EaseOutQuint,
            ..Self::default()
        }
    }

    /// Returns `true` when animations should actually play given the OS `reduce_motion` flag.
    pub fn is_active(&self, reduce_motion: bool) -> bool {
        self.enabled && !(self.respect_reduce_motion && reduce_motion)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DockTransitionKind {
    Opening,
    Closing,
}

pub(super) struct DockTransition {
    pub kind: DockTransitionKind,
    pub generation: u64,
    pub duration: Duration,
    pub from_factor: f32,
    pub to_factor: f32,
    pub started_at: std::time::Instant,
    pub _task: gpui::Task<()>,
}

impl DockTransition {
    pub fn current_factor(&self, easing: PanelEasing) -> f32 {
        let total = self.duration.as_secs_f32().max(0.001);
        let raw_t = (self.started_at.elapsed().as_secs_f32() / total).clamp(0.0, 1.0);
        self.from_factor + (self.to_factor - self.from_factor) * easing.eval(raw_t)
    }
}

/// Scales a base transition duration proportionally to the remaining normalized travel distance.
pub(super) fn scaled_transition_duration(base: Duration, from_factor: f32, to_factor: f32) -> Duration {
    let distance = (to_factor - from_factor).abs().clamp(0.0, 1.0);
    if distance <= 0.0 || base.is_zero() {
        return Duration::ZERO;
    }
    let scaled = base.mul_f32(distance);
    let floor = Duration::from_millis(40).min(base);
    scaled.max(floor)
}

pub(super) struct PanelSwitchTransition {
    pub generation: u64,
    pub duration: Duration,
    pub _task: gpui::Task<()>,
}

pub(super) fn slot_index(slot: PanelSlot) -> usize {
    match slot {
        PanelSlot::MainLeft => 0,
        PanelSlot::MainCenter => 1,
        PanelSlot::MainBottom => 2,
        PanelSlot::MainRight => 3,
    }
}

/// Computes `(visible_size, opacity)` for a sliding dock container at normalized `factor` (`0..=1`).
pub(super) fn dock_frame_metrics(total_size: f32, factor: f32) -> (f32, f32) {
    let f = factor.clamp(0.0, 1.0);
    let visible_size = (total_size.max(0.0) * f).max(0.0);
    let opacity = if f <= 0.001 {
        0.0
    } else {
        (0.2 + 0.8 * f).clamp(0.0, 1.0)
    };
    (visible_size, opacity)
}
