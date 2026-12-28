use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaretKey {
    pub entity_id: gpui::EntityId,
    pub offset: usize,
    pub revision: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct CaretMotion {
    from: gpui::Bounds<Pixels>,
    to: gpui::Bounds<Pixels>,
    started_at: std::time::Instant,
    last_activity_at: std::time::Instant,
    last_key: Option<CaretKey>,
    initialized: bool,
}

impl CaretMotion {
    pub(crate) const GLIDE_DURATION: std::time::Duration = std::time::Duration::from_millis(85);
    pub(crate) const BLINK_IDLE_DELAY: std::time::Duration = std::time::Duration::from_millis(520);
    const BLINK_PERIOD_SECS: f32 = 1.1;
    const MAX_GLIDE_DISTANCE: f32 = 240.0;

    pub(crate) fn new() -> Self {
        let now = std::time::Instant::now();
        let zero = gpui::Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(0.), px(0.)));
        Self {
            from: zero,
            to: zero,
            started_at: now,
            last_activity_at: now,
            last_key: None,
            initialized: false,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.initialized = false;
        self.last_key = None;
    }

    fn current_bounds(&self, now: std::time::Instant) -> gpui::Bounds<Pixels> {
        if self.from == self.to {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.started_at);
        let t = (elapsed.as_secs_f32() / Self::GLIDE_DURATION.as_secs_f32()).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        let lerp = |a: Pixels, b: Pixels| -> Pixels {
            let a = f32::from(a);
            let b = f32::from(b);
            px(a + (b - a) * eased)
        };
        gpui::Bounds::new(
            gpui::point(
                lerp(self.from.origin.x, self.to.origin.x),
                lerp(self.from.origin.y, self.to.origin.y),
            ),
            gpui::size(
                lerp(self.from.size.width, self.to.size.width),
                lerp(self.from.size.height, self.to.size.height),
            ),
        )
    }

    /// Resolve the animated caret bounds, opacity, and whether another animation
    /// frame should be requested.
    pub(crate) fn resolve(
        &mut self,
        key: CaretKey,
        target: gpui::Bounds<Pixels>,
        now: std::time::Instant,
        reduce_motion: bool,
    ) -> (gpui::Bounds<Pixels>, f32, bool) {
        if reduce_motion {
            self.from = target;
            self.to = target;
            self.started_at = now;
            self.last_activity_at = now;
            self.last_key = Some(key);
            self.initialized = true;
            return (target, 1.0, false);
        }

        if !self.initialized {
            self.from = target;
            self.to = target;
            self.started_at = now;
            self.last_activity_at = now;
            self.last_key = Some(key);
            self.initialized = true;
            return (target, 1.0, !cfg!(test));
        }

        if self.last_key == Some(key) {
            // Same logical caret: keep it locked to scroll/resize shifts with zero lag.
            if target != self.to {
                let dx = target.origin.x - self.to.origin.x;
                let dy = target.origin.y - self.to.origin.y;
                self.from.origin.x += dx;
                self.from.origin.y += dy;
                self.to = target;
            }
        } else {
            let current = self.current_bounds(now);
            let dx = f32::from(target.origin.x - current.origin.x);
            let dy = f32::from(target.origin.y - current.origin.y);
            let dist = dx.hypot(dy);
            if dist > Self::MAX_GLIDE_DISTANCE || dist < 0.5 {
                self.from = target;
                self.to = target;
            } else {
                self.from = current;
                self.to = target;
            }
            self.started_at = now;
            self.last_activity_at = now;
            self.last_key = Some(key);
        }

        let visual = self.current_bounds(now);
        let elapsed = now.saturating_duration_since(self.started_at);
        let gliding = self.from != self.to && elapsed < Self::GLIDE_DURATION;
        if !gliding {
            self.from = self.to;
        }

        let idle = now.saturating_duration_since(self.last_activity_at);
        let alpha = if idle < Self::BLINK_IDLE_DELAY || cfg!(test) {
            1.0
        } else {
            let blink_secs = (idle - Self::BLINK_IDLE_DELAY).as_secs_f32();
            let wave = 0.5 + 0.5 * (blink_secs * std::f32::consts::TAU / Self::BLINK_PERIOD_SECS).cos();
            0.16 + 0.84 * wave
        };

        let needs_next_frame = gliding || !cfg!(test);
        (visual, alpha, needs_next_frame)
    }
}
