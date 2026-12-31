//! Two-pane layout for hosts that mount at most one entity per module.
//! The host handles activation and decides which resources may coexist.
const HISTORY_LIMIT: usize = 40;
const DEFAULT_RATIO: f32 = 0.52;

pub struct PaneGroup<R> {
    pub primary: R,
    pub secondary: Option<R>,
    ratio: f32,
    back: Vec<R>,
    forward: Vec<R>,
}

impl<R: Copy + Eq> PaneGroup<R> {
    pub fn new(primary: R, ratio: Option<f32>) -> Self {
        let mut panes = Self {
            primary,
            secondary: None,
            ratio: DEFAULT_RATIO,
            back: Vec::new(),
            forward: Vec::new(),
        };
        if let Some(ratio) = ratio {
            panes.resize(ratio);
        }
        panes
    }

    pub fn ratio(&self) -> f32 {
        self.ratio
    }

    pub fn resize(&mut self, ratio: f32) {
        if ratio.is_finite() {
            self.ratio = ratio.clamp(0.28, 0.72);
        }
    }

    pub fn swap(&mut self) -> bool {
        let Some(other) = &mut self.secondary else {
            return false;
        };
        std::mem::swap(&mut self.primary, other);
        true
    }

    pub fn history(&self) -> &[R] {
        &self.back
    }
    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn navigate(&mut self, target: R, record: bool) -> bool {
        if self.primary == target {
            return false;
        }
        if record {
            self.back.push(self.primary);
            if self.back.len() > HISTORY_LIMIT {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        self.primary = target;
        true
    }

    // Return the destination before activation so the host can deactivate the previous view.
    pub fn back_target(&mut self) -> Option<R> {
        let target = self.back.pop()?;
        self.forward.push(self.primary);
        Some(target)
    }
    pub fn forward_target(&mut self) -> Option<R> {
        let target = self.forward.pop()?;
        self.back.push(self.primary);
        Some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_without_secondary_does_not_duplicate_the_primary() {
        let mut panes = PaneGroup::new(1, Some(f32::NAN));
        assert_eq!(panes.ratio(), DEFAULT_RATIO);
        assert!(!panes.swap());
        assert_eq!(panes.secondary, None);
        panes.secondary = Some(2);
        assert!(panes.swap());
        assert_eq!((panes.primary, panes.secondary), (2, Some(1)));
        panes.resize(1.0);
        assert_eq!(panes.ratio(), 0.72);
    }

    #[test]
    fn history_is_bounded_and_new_navigation_clears_forward() {
        let mut panes = PaneGroup::new(0, None);
        for target in 1..=50 {
            panes.navigate(target, true);
        }
        assert_eq!(panes.history().len(), HISTORY_LIMIT);
        let previous = panes.back_target().unwrap();
        assert_eq!((previous, panes.primary), (49, 50));
        panes.navigate(previous, false);
        assert_eq!(panes.forward_target(), Some(50));
        panes.navigate(50, false);
        assert_eq!(panes.back_target(), Some(49));
        panes.navigate(49, false);
        panes.navigate(100, true);
        assert!(!panes.can_forward());
    }
}
