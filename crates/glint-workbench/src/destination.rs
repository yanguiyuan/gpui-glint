use super::*;
use glint_platform::workspace::ItemId;
use glint_workbench_core::pane::TabWorkspace;

/// Items keep their identity across pane moves. The empty workspace is also navigable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    Route(Route),
    Item(ItemId),
    Workspace,
}

impl Destination {
    pub fn workspace(tabs: &TabWorkspace) -> Self {
        tabs.active_item()
            .map_or(Self::Workspace, |item| Self::Item(item.id()))
    }
}

/// One timeline for rail navigation, resource opens, tab selection and history replay.
pub(crate) struct NavigationHistory {
    pub(super) current: Destination,
    back: Vec<Destination>,
    forward: Vec<Destination>,
}

impl NavigationHistory {
    pub fn new(route: Route) -> Self {
        Self {
            current: Destination::Route(route),
            back: Vec::new(),
            forward: Vec::new(),
        }
    }

    pub fn in_workspace(&self) -> bool {
        !matches!(self.current, Destination::Route(_))
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }
    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn recent_routes(&self) -> Vec<Route> {
        self.back
            .iter()
            .filter_map(|target| match target {
                Destination::Route(route) => Some(*route),
                _ => None,
            })
            .collect()
    }

    pub fn select(&mut self, target: Destination, record: bool) {
        if self.current == target {
            return;
        }
        if matches!(target, Destination::Item(_)) {
            // The first document replaces the empty workspace in both directions.
            self.forget(Destination::Workspace);
        }
        if record {
            if self.back.len() == 40 {
                self.back.remove(0);
            }
            if self.current != Destination::Workspace || !matches!(target, Destination::Item(_)) {
                self.back.push(self.current);
            }
            self.forward.clear();
        }
        self.current = target;
        while self.back.last() == Some(&target) {
            self.back.pop();
        }
        while self.forward.last() == Some(&target) {
            self.forward.pop();
        }
    }

    pub fn forget(&mut self, target: Destination) {
        self.back.retain(|entry| *entry != target);
        self.forward.retain(|entry| *entry != target);
    }

    pub fn forget_module(&mut self, module: ModuleKind) {
        let keep = |target: &Destination| !matches!(target, Destination::Route(route) if route.module() == module);
        self.back.retain(keep);
        self.forward.retain(keep);
    }

    pub(super) fn step(&mut self, forward: bool) -> Option<Destination> {
        let (from, to) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        let next = from.pop()?;
        to.push(self.current);
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Destination::{Item, Workspace};

    fn replay(history: &mut NavigationHistory, forward: bool) -> Destination {
        let next = history.step(forward).unwrap();
        history.select(next, false);
        next
    }

    #[test]
    fn routes_and_items_share_history_and_new_navigation_discards_forward() {
        let home = navigation::default_home_route();
        let mut history = NavigationHistory::new(home);
        let first = Item(ItemId(1));
        let second = Item(ItemId(2));
        history.select(Workspace, true);
        history.select(first, true);
        history.select(first, true);
        history.select(second, true);
        history.select(Destination::Route(Route::Settings), true);
        assert_eq!(replay(&mut history, false), second);
        assert_eq!(replay(&mut history, false), first);
        assert_eq!(replay(&mut history, false), Destination::Route(home));
        assert!(!history.can_back());
        assert_eq!(replay(&mut history, true), first);
        history.select(Item(ItemId(3)), true);
        assert!(!history.can_forward());
    }

    #[test]
    fn closed_items_and_popped_routes_are_not_replayed() {
        let mut history = NavigationHistory::new(Route::Plugins);
        history.select(Item(ItemId(1)), true);
        history.select(Destination::Route(Route::Settings), true);
        history.select(Item(ItemId(2)), true);
        replay(&mut history, false);
        history.forget(Item(ItemId(2)));
        history.forget_module(ModuleKind::Plugins);
        assert!(!history.can_forward());
        assert_eq!(replay(&mut history, false), Item(ItemId(1)));
        assert!(!history.can_back());
    }

    #[test]
    fn navigation_history_is_bounded() {
        let mut history = NavigationHistory::new(Route::Settings);
        for i in 1..100 {
            history.select(Item(ItemId(i)), true);
        }
        assert_eq!(history.back.len(), 40);
    }
}
