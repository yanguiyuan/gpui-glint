use futures::StreamExt;
use gpui::{App, Global, Task};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol, NSString};

struct PreferencesObserver {
    center: Retained<NSNotificationCenter>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    _worker: Task<()>,
}
impl Global for PreferencesObserver {}

impl Drop for PreferencesObserver {
    fn drop(&mut self) {
        // SAFETY: The token was issued by this notification center.
        unsafe { self.center.removeObserver(self.token.as_ref()) };
    }
}

pub fn observe(cx: &mut App) {
    if cx.try_global::<PreferencesObserver>().is_some() {
        return;
    }
    apply(cx);
    let (send, mut changes) = futures::channel::mpsc::unbounded();
    let callback = block2::RcBlock::new(move |_: std::ptr::NonNull<NSNotification>| {
        let _ = send.unbounded_send(());
    });
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    let name = NSString::from_str("NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification");
    // SAFETY: The block only posts to a thread-safe channel; the center retains it.
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(&name), None, None, &callback)
    };
    let worker = cx.spawn(async move |cx| {
        while changes.next().await.is_some() {
            cx.update(apply);
        }
    });
    cx.set_global(PreferencesObserver {
        center,
        token,
        _worker: worker,
    });
}

fn apply(cx: &mut App) {
    let workspace = NSWorkspace::sharedWorkspace();
    // SAFETY: Both NSWorkspace properties return Objective-C BOOL and are read on the main thread.
    let motion: bool =
        unsafe { objc2::msg_send![&*workspace, accessibilityDisplayShouldReduceMotion] };
    let transparency: bool =
        unsafe { objc2::msg_send![&*workspace, accessibilityDisplayShouldReduceTransparency] };
    cx.set_reduce_motion(motion);
    crate::desktop::set_reduce_transparency(cx, transparency);
}
