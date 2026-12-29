//! Hears from macOS that the Mac woke.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2_app_kit::{NSWorkspace, NSWorkspaceDidWakeNotification};
use objc2_foundation::{NSNotification, NSNotificationCenter};

/// Calls `woke` after each sleep of the Mac, for the rest of the app's life. It runs on the main
/// thread, so it must not block.
pub fn on_wake(woke: impl Fn() + Send + 'static) {
    // The wake is posted only in the center of the workspace, not in the default one.
    observe(&NSWorkspace::sharedWorkspace().notificationCenter(), woke);
}

fn observe(center: &NSNotificationCenter, woke: impl Fn() + Send + 'static) {
    let block = RcBlock::new(move |_: NonNull<NSNotification>| woke());
    // SAFETY: the block is `Send`, and without a queue it runs on the thread that posts. The
    // center keeps the block and the observer until somebody removes it, which nobody does.
    unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidWakeNotification),
            None,
            None,
            &block,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use objc2_app_kit::NSWorkspaceWillSleepNotification;

    use super::*;

    /// In a center of its own: nobody else hears of it.
    #[test]
    fn each_wake_of_the_mac_is_heard_and_nothing_else() {
        let center = NSNotificationCenter::new();
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        observe(&center, move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        // SAFETY: the names are statics of AppKit, and there is no object.
        unsafe {
            center.postNotificationName_object(NSWorkspaceWillSleepNotification, None);
            assert_eq!(wakes.load(Ordering::SeqCst), 0);
            center.postNotificationName_object(NSWorkspaceDidWakeNotification, None);
            center.postNotificationName_object(NSWorkspaceDidWakeNotification, None);
        }
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
    }
}
