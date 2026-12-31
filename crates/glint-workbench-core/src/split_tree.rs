//! Recursive horizontal/vertical split tree (`PaneNode`) with visible-bounds
//! ratio clamping, automatic empty-leaf merging, and `SnapshotNode` conversion.

use crate::pane::{PaneId, TabWorkspace};
use glint_platform::snapshot::{SnapshotNode, SplitAxis};
use gpui::App;

const DEFAULT_RATIO: f32 = 0.5;
const MIN_RATIO: f32 = 0.15;
const MAX_RATIO: f32 = 0.85;

#[derive(Clone, Debug, PartialEq)]
pub enum PaneNode {
    Leaf(PaneId),
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}

impl PaneNode {
    pub fn contains(&self, target: PaneId) -> bool {
        match self {
            Self::Leaf(id) => *id == target,
            Self::Split { first, second, .. } => first.contains(target) || second.contains(target),
        }
    }

    pub fn leaf_ids(&self, out: &mut Vec<PaneId>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Split { first, second, .. } => {
                first.leaf_ids(out);
                second.leaf_ids(out);
            }
        }
    }

    pub fn leaf_count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { first, second, .. } => first.leaf_count() + second.leaf_count(),
        }
    }

    fn split_leaf(
        &mut self,
        target: PaneId,
        axis: SplitAxis,
        new_pane: PaneId,
        ratio: f32,
    ) -> bool {
        match self {
            Self::Leaf(id) if *id == target => {
                let first = Box::new(Self::Leaf(target));
                let second = Box::new(Self::Leaf(new_pane));
                *self = Self::Split {
                    axis,
                    ratio: clamp_ratio(ratio),
                    first,
                    second,
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { first, second, .. } => {
                first.split_leaf(target, axis, new_pane, ratio)
                    || second.split_leaf(target, axis, new_pane, ratio)
            }
        }
    }

    /// Remove `target` if it is not the sole root leaf; collapses the parent split into its sibling.
    fn remove_leaf(self, target: PaneId) -> (Self, bool) {
        match self {
            Self::Leaf(id) => (Self::Leaf(id), false),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                if matches!(*first, Self::Leaf(id) if id == target) {
                    return (*second, true);
                }
                if matches!(*second, Self::Leaf(id) if id == target) {
                    return (*first, true);
                }
                let (next_first, removed_first) = first.remove_leaf(target);
                if removed_first {
                    return (
                        Self::Split {
                            axis,
                            ratio,
                            first: Box::new(next_first),
                            second,
                        },
                        true,
                    );
                }
                let (next_second, removed_second) = second.remove_leaf(target);
                (
                    Self::Split {
                        axis,
                        ratio,
                        first: Box::new(next_first),
                        second: Box::new(next_second),
                    },
                    removed_second,
                )
            }
        }
    }

    fn replace_leaf(&mut self, a: PaneId, b: PaneId) {
        match self {
            Self::Leaf(id) => {
                if *id == a {
                    *id = b;
                } else if *id == b {
                    *id = a;
                }
            }
            Self::Split { first, second, .. } => {
                first.replace_leaf(a, b);
                second.replace_leaf(a, b);
            }
        }
    }

    fn resize_at(&mut self, path: &[bool], ratio: f32) -> bool {
        match self {
            Self::Leaf(_) => false,
            Self::Split {
                ratio: current,
                first,
                second,
                ..
            } => match path.split_first() {
                None => {
                    *current = clamp_ratio(ratio);
                    true
                }
                Some((false, rest)) => first.resize_at(rest, ratio),
                Some((true, rest)) => second.resize_at(rest, ratio),
            },
        }
    }

    pub fn to_snapshot(&self, tabs: &TabWorkspace, cx: &App) -> SnapshotNode {
        match self {
            Self::Leaf(id) => tabs
                .pane(*id)
                .map(|pane| pane.to_snapshot(cx))
                .unwrap_or_else(|| SnapshotNode::Pane {
                    active: None,
                    items: Vec::new(),
                }),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => SnapshotNode::Split {
                axis: *axis,
                ratio: clamp_ratio(*ratio),
                first: Box::new(first.to_snapshot(tabs, cx)),
                second: Box::new(second.to_snapshot(tabs, cx)),
            },
        }
    }
}

/// Root container enforcing that at least one [`PaneId`] always exists.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitTree {
    root: PaneNode,
}

impl SplitTree {
    pub fn single(root_pane: PaneId) -> Self {
        Self {
            root: PaneNode::Leaf(root_pane),
        }
    }

    /// Map an existing two-pane layout into a single-leaf or two-leaf horizontal split tree.
    pub fn from_two_pane(primary: PaneId, secondary: Option<(PaneId, f32)>) -> Self {
        match secondary {
            Some((sec, ratio)) if sec != primary => Self {
                root: PaneNode::Split {
                    axis: SplitAxis::Horizontal,
                    ratio: clamp_ratio(ratio),
                    first: Box::new(PaneNode::Leaf(primary)),
                    second: Box::new(PaneNode::Leaf(sec)),
                },
            },
            _ => Self::single(primary),
        }
    }

    pub fn root(&self) -> &PaneNode {
        &self.root
    }

    pub fn leaf_count(&self) -> usize {
        self.root.leaf_count()
    }

    pub fn leaf_ids(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.root.leaf_ids(&mut out);
        out
    }

    pub fn split_pane(&mut self, target: PaneId, axis: SplitAxis, new_pane: PaneId) -> bool {
        if target == new_pane || self.root.contains(new_pane) {
            return false;
        }
        self.root.split_leaf(target, axis, new_pane, DEFAULT_RATIO)
    }

    /// Resize a split node identified by `path` (`false` = first child, `true` = second child),
    /// clamping the ratio so both panes remain at least `min_pane_px` inside `available_px`.
    pub fn resize_split(
        &mut self,
        path: &[bool],
        desired_ratio: f32,
        available_px: f32,
        min_pane_px: f32,
    ) -> bool {
        if !desired_ratio.is_finite() {
            return false;
        }
        let clamped = if available_px.is_finite() && available_px > 0.0 && min_pane_px > 0.0 {
            let min_bound = (min_pane_px / available_px).clamp(MIN_RATIO, 0.45);
            let max_bound = (1.0 - min_bound).clamp(0.55, MAX_RATIO);
            desired_ratio.clamp(min_bound, max_bound)
        } else {
            clamp_ratio(desired_ratio)
        };
        self.root.resize_at(path, clamped)
    }

    /// Collapse an empty leaf pane into its sibling. Never removes the sole remaining root pane.
    pub fn collapse_pane(&mut self, target: PaneId) -> bool {
        if self.root.leaf_count() <= 1 || !self.root.contains(target) {
            return false;
        }
        let placeholder = PaneNode::Leaf(target);
        let old_root = std::mem::replace(&mut self.root, placeholder);
        let (next_root, removed) = old_root.remove_leaf(target);
        self.root = next_root;
        removed
    }

    pub fn swap_panes(&mut self, a: PaneId, b: PaneId) -> bool {
        if a == b || !self.root.contains(a) || !self.root.contains(b) {
            return false;
        }
        self.root.replace_leaf(a, b);
        true
    }

    pub fn to_snapshot(&self, tabs: &TabWorkspace, cx: &App) -> SnapshotNode {
        self.root.to_snapshot(tabs, cx)
    }
}

fn clamp_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(MIN_RATIO, MAX_RATIO)
    } else {
        DEFAULT_RATIO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_horizontal_and_vertical_splits_clamp_resize_and_collapse_empty_leaves() {
        let p1 = PaneId(1);
        let p2 = PaneId(2);
        let p3 = PaneId(3);
        let mut tree = SplitTree::from_two_pane(p1, Some((p2, 0.6)));
        assert_eq!(tree.leaf_count(), 2);

        // Split right pane vertically to create a nested 3-pane layout.
        assert!(tree.split_pane(p2, SplitAxis::Vertical, p3));
        assert_eq!(tree.leaf_ids(), vec![p1, p2, p3]);

        // Duplicate pane IDs are rejected.
        assert!(!tree.split_pane(p1, SplitAxis::Horizontal, p3));

        // Dragging beyond visible bounds clamps to min_pane_px / available_px.
        assert!(tree.resize_split(&[], 0.99, 1000.0, 200.0));
        let PaneNode::Split { ratio, .. } = tree.root() else {
            panic!("expected root split");
        };
        assert!((*ratio - 0.8).abs() < 1e-5);

        // Swap works across nested leaves; single-pane swap is a no-op.
        assert!(tree.swap_panes(p1, p3));
        assert_eq!(tree.leaf_ids(), vec![p3, p2, p1]);

        // Collapse empty leaf p2 -> sibling p1 promotes cleanly.
        assert!(tree.collapse_pane(p2));
        assert_eq!(tree.leaf_ids(), vec![p3, p1]);

        // Collapse p3 -> single root leaf p1 remains; further collapse is rejected.
        assert!(tree.collapse_pane(p3));
        assert_eq!(tree.leaf_ids(), vec![p1]);
        assert!(!tree.collapse_pane(p1));
        assert!(!tree.swap_panes(p1, p1));
    }
}
