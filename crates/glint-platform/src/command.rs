//! Ordered command contributions shared by palette rendering and dispatch.

use gpui_glint::components::CommandItem;

#[derive(Debug, PartialEq, Eq)]
pub struct DuplicateCommandId(pub String);

impl std::fmt::Display for DuplicateCommandId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "duplicate command ID {:?}", self.0)
    }
}

impl std::error::Error for DuplicateCommandId {}

/// The host defines the action type. Each displayed item has exactly one action.
/// Iteration keeps registration order, including the order within palette groups.
pub struct CommandRegistry<T> {
    entries: Vec<(CommandItem, T)>,
}

impl<T> Default for CommandRegistry<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<T> CommandRegistry<T> {
    pub fn register(&mut self, item: CommandItem, action: T) -> Result<(), DuplicateCommandId> {
        if self.resolve(item.id.as_ref()).is_some() {
            return Err(DuplicateCommandId(item.id.to_string()));
        }
        self.entries.push((item, action));
        Ok(())
    }

    pub fn unregister(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|(item, _)| item.id.as_ref() != id);
        self.entries.len() != before
    }

    pub fn items(&self) -> impl ExactSizeIterator<Item = &CommandItem> {
        self.entries.iter().map(|(item, _)| item)
    }

    pub fn resolve(&self, id: &str) -> Option<&T> {
        self.entries
            .iter()
            .find(|(item, _)| item.id.as_ref() == id)
            .map(|(_, action)| action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_does_not_replace_the_original_action_or_label() {
        let mut registry = CommandRegistry::default();
        registry
            .register(CommandItem::new("z", "first"), 1)
            .unwrap();
        registry
            .register(CommandItem::new("a", "second"), 2)
            .unwrap();
        assert_eq!(
            registry.register(CommandItem::new("z", "replacement"), 3),
            Err(DuplicateCommandId("z".to_owned()))
        );
        assert_eq!(registry.resolve("z"), Some(&1));
        assert_eq!(registry.resolve("missing"), None);
        let labels: Vec<&str> = registry.items().map(|item| item.label.as_ref()).collect();
        assert_eq!(labels, ["first", "second"]);
        assert!(registry.unregister("z"));
        assert!(!registry.unregister("z"));
        assert_eq!(registry.resolve("z"), None);
        assert_eq!(registry.items().len(), 1);
    }
}
