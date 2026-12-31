//! Fallback placeholder view for [`crate::vault::VaultHandle::unavailable`].

use gpui::{Context, IntoElement, Render, Window, div};

pub(crate) struct UnavailableVaultView;

impl Render for UnavailableVaultView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
