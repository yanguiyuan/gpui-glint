//! Optional host-provided resolver for inline web-link favicons in Markdown cards.
//! Pure L4 UI hook: hosts supply decoding/caching/fetching without adding business logic here.

#[cfg(feature = "markdown")]
use super::CodeCard;
use gpui::{App, RenderImage, WeakEntity};
use std::sync::{Arc, RwLock};

#[cfg(feature = "markdown")]
pub type WebLinkIconResolver = Arc<
    dyn Fn(&str, WeakEntity<CodeCard>, &mut App) -> Option<Arc<RenderImage>> + Send + Sync,
>;

#[cfg(not(feature = "markdown"))]
pub type WebLinkIconResolver =
    Arc<dyn Fn(&str, WeakEntity<gpui::Empty>, &mut App) -> Option<Arc<RenderImage>> + Send + Sync>;

static RESOLVER: RwLock<Option<WebLinkIconResolver>> = RwLock::new(None);

pub fn set_web_link_icon_resolver(resolver: WebLinkIconResolver) {
    if let Ok(mut guard) = RESOLVER.write() {
        *guard = Some(resolver);
    }
}

#[cfg(feature = "markdown")]
pub(crate) fn resolve_web_link_icon(
    url: &str,
    card: WeakEntity<CodeCard>,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let resolver = RESOLVER.read().ok()?.clone()?;
    resolver(url, card, cx)
}
