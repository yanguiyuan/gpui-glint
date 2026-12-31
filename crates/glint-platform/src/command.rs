//! Ordered command contributions shared by palette rendering, shortcuts,
//! and Agent/MCP dispatch with unified scope and permission checks.

use crate::workspace::WorkspaceId;
use gpui_glint::components::CommandItem;

#[derive(Debug, PartialEq, Eq)]
pub struct DuplicateCommandId(pub String);

impl std::fmt::Display for DuplicateCommandId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "duplicate command ID {:?}", self.0)
    }
}

impl std::error::Error for DuplicateCommandId {}

/// Focus dispatch priority: Widget > ActiveItem > Window > Application.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CommandScope {
    Widget = 0,
    ActiveItem = 1,
    Window = 2,
    Application = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandCaller {
    User,
    Agent,
    Mcp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandContext {
    pub active_scope: CommandScope,
    pub caller: CommandCaller,
    pub workspace: Option<WorkspaceId>,
}

impl Default for CommandContext {
    fn default() -> Self {
        Self {
            active_scope: CommandScope::Window,
            caller: CommandCaller::User,
            workspace: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandRule {
    pub scope: CommandScope,
    pub allow_agent: bool,
    pub allow_mcp: bool,
    pub needs_confirmation: Option<&'static str>,
}

impl Default for CommandRule {
    fn default() -> Self {
        Self {
            scope: CommandScope::Window,
            allow_agent: false,
            allow_mcp: false,
            needs_confirmation: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandDecision<'a, T> {
    Allowed(&'a T),
    NeedsConfirmation { action: &'a T, prompt: &'static str },
    Denied(String),
    NotFound,
}

/// The host defines the action type. Each displayed item has exactly one action.
/// Iteration keeps registration order, including the order within palette groups.
pub struct CommandRegistry<T> {
    entries: Vec<(CommandItem, CommandRule, T)>,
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
        self.register_with_rule(item, CommandRule::default(), action)
    }

    pub fn register_with_rule(
        &mut self,
        item: CommandItem,
        rule: CommandRule,
        action: T,
    ) -> Result<(), DuplicateCommandId> {
        if self.resolve(item.id.as_ref()).is_some() {
            return Err(DuplicateCommandId(item.id.to_string()));
        }
        self.entries.push((item, rule, action));
        Ok(())
    }

    pub fn unregister(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|(item, _, _)| item.id.as_ref() != id);
        self.entries.len() != before
    }

    pub fn items(&self) -> impl ExactSizeIterator<Item = &CommandItem> {
        self.entries.iter().map(|(item, _, _)| item)
    }

    pub fn resolve(&self, id: &str) -> Option<&T> {
        self.entries
            .iter()
            .find(|(item, _, _)| item.id.as_ref() == id)
            .map(|(_, _, action)| action)
    }

    /// Evaluates scope availability and caller authorization before execution.
    /// Searching a command in the palette does not grant Agent or MCP permission.
    pub fn authorize(&self, id: &str, ctx: &CommandContext) -> CommandDecision<'_, T> {
        let Some((_, rule, action)) = self
            .entries
            .iter()
            .find(|(item, _, _)| item.id.as_ref() == id)
        else {
            return CommandDecision::NotFound;
        };
        if ctx.active_scope > rule.scope {
            return CommandDecision::Denied(format!(
                "command {id:?} requires scope {:?}, active scope is {:?}",
                rule.scope, ctx.active_scope
            ));
        }
        match ctx.caller {
            CommandCaller::User => {}
            CommandCaller::Agent if !rule.allow_agent => {
                return CommandDecision::Denied(format!("agent cannot execute {id:?}"));
            }
            CommandCaller::Mcp if !rule.allow_mcp => {
                return CommandDecision::Denied(format!("MCP cannot execute {id:?}"));
            }
            _ => {}
        }
        if let Some(prompt) = rule.needs_confirmation {
            CommandDecision::NeedsConfirmation { action, prompt }
        } else {
            CommandDecision::Allowed(action)
        }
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

    #[test]
    fn authorize_enforces_scope_priority_caller_and_confirmation() {
        let mut registry = CommandRegistry::default();
        registry
            .register_with_rule(
                CommandItem::new("api.sendRequest", "Send Request"),
                CommandRule {
                    scope: CommandScope::ActiveItem,
                    allow_agent: true,
                    allow_mcp: false,
                    needs_confirmation: Some("Send HTTP request?"),
                },
                "send",
            )
            .unwrap();

        // Window focus cannot trigger an ActiveItem-scoped command.
        let window_ctx = CommandContext {
            active_scope: CommandScope::Window,
            caller: CommandCaller::User,
            workspace: None,
        };
        assert!(matches!(
            registry.authorize("api.sendRequest", &window_ctx),
            CommandDecision::Denied(_)
        ));

        // Widget focus (more specific than ActiveItem) can trigger it, requiring confirmation.
        let widget_user = CommandContext {
            active_scope: CommandScope::Widget,
            caller: CommandCaller::User,
            workspace: None,
        };
        assert_eq!(
            registry.authorize("api.sendRequest", &widget_user),
            CommandDecision::NeedsConfirmation {
                action: &"send",
                prompt: "Send HTTP request?"
            }
        );

        // MCP caller is denied even in ActiveItem scope.
        let mcp_ctx = CommandContext {
            active_scope: CommandScope::ActiveItem,
            caller: CommandCaller::Mcp,
            workspace: None,
        };
        assert!(matches!(
            registry.authorize("api.sendRequest", &mcp_ctx),
            CommandDecision::Denied(_)
        ));
    }
}
