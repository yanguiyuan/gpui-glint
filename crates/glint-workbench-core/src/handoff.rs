//! Safe cross-window entity handoff protocol with native child-window hiding
//! (e.g. WebView2) and automatic rollback on failure.

use glint_platform::workspace::WindowId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoffError {
    TargetCreationFailed(String),
    EntityTransferFailed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoffReceipt {
    pub from: WindowId,
    pub to: WindowId,
}

/// Ordered cross-window transfer:
/// 1. Hide native child window (e.g. WebView) before touching window ownership.
/// 2. Establish target window / slot.
/// 3. Transfer entity ownership to target.
/// 4. Release source slot.
///
/// If step 2 or 3 fails, original ownership and native child visibility are restored.
pub struct CrossWindowHandoff;

impl CrossWindowHandoff {
    pub fn execute<H, R, E, T, L>(
        from: WindowId,
        to: WindowId,
        mut hide_native: H,
        mut restore_native: R,
        mut establish_target: E,
        mut transfer_entity: T,
        mut release_source: L,
    ) -> Result<HandoffReceipt, HandoffError>
    where
        H: FnMut(),
        R: FnMut(),
        E: FnMut(WindowId) -> Result<(), String>,
        T: FnMut(WindowId, WindowId) -> Result<(), String>,
        L: FnMut(WindowId),
    {
        hide_native();
        if let Err(err) = establish_target(to) {
            restore_native();
            return Err(HandoffError::TargetCreationFailed(err));
        }
        if let Err(err) = transfer_entity(from, to) {
            restore_native();
            return Err(HandoffError::EntityTransferFailed(err));
        }
        release_source(from);
        Ok(HandoffReceipt { from, to })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn handoff_follows_hide_establish_transfer_release_order() {
        let steps = RefCell::new(Vec::new());
        let receipt = CrossWindowHandoff::execute(
            WindowId(1),
            WindowId(2),
            || steps.borrow_mut().push("hide_native"),
            || steps.borrow_mut().push("restore_native"),
            |_| {
                steps.borrow_mut().push("establish_target");
                Ok(())
            },
            |_, _| {
                steps.borrow_mut().push("transfer_entity");
                Ok(())
            },
            |_| steps.borrow_mut().push("release_source"),
        )
        .unwrap();

        assert_eq!(
            receipt,
            HandoffReceipt {
                from: WindowId(1),
                to: WindowId(2)
            }
        );
        assert_eq!(
            *steps.borrow(),
            vec![
                "hide_native",
                "establish_target",
                "transfer_entity",
                "release_source"
            ]
        );
    }

    #[test]
    fn handoff_restores_native_and_preserves_source_on_failure() {
        let steps = RefCell::new(Vec::new());
        let err = CrossWindowHandoff::execute(
            WindowId(1),
            WindowId(2),
            || steps.borrow_mut().push("hide_native"),
            || steps.borrow_mut().push("restore_native"),
            |_| {
                steps.borrow_mut().push("establish_target");
                Ok(())
            },
            |_, _| {
                steps.borrow_mut().push("transfer_entity");
                Err("window closed".into())
            },
            |_| steps.borrow_mut().push("release_source"),
        )
        .unwrap_err();

        assert_eq!(
            err,
            HandoffError::EntityTransferFailed("window closed".into())
        );
        assert_eq!(
            *steps.borrow(),
            vec![
                "hide_native",
                "establish_target",
                "transfer_entity",
                "restore_native"
            ]
        );
    }
}
