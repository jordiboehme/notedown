//! The setting "Reduce motion" of macOS.

use std::ptr::NonNull;

use block2::RcBlock;
use egui::Context;
use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};
use objc2_foundation::NSNotification;

use crate::theme;

/// Gives `ctx` the setting, now and every time it changes. macOS sends a message then, so nothing
/// has to ask again and again. Call it once, on the main thread.
pub(crate) fn follow(ctx: &Context) {
    follow_with(ctx, || {
        NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    });
}

fn follow_with(ctx: &Context, read: impl Fn() -> bool + Send + Sync + 'static) {
    theme::set_less_motion(ctx, read());
    let ctx = ctx.clone();
    let changed = RcBlock::new(move |_: NonNull<NSNotification>| {
        theme::set_less_motion(&ctx, read());
        ctx.request_repaint();
    });
    // SAFETY: the name is the one of AppKit, there is no object and no queue, and the block may
    // run on any thread, because what it holds is Send and Sync. The center keeps the block, and
    // it stays for as long as the app runs.
    unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                None,
                None,
                &changed,
            );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::metrics;

    fn times(ctx: &Context) -> [f32; 2] {
        [egui::Theme::Light, egui::Theme::Dark].map(|theme| ctx.style_of(theme).animation_time)
    }

    /// The message is the one macOS sends, only the value is ours.
    #[test]
    fn a_change_of_the_setting_changes_the_motion_at_once() {
        let less = Arc::new(AtomicBool::new(true));
        let ctx = Context::default();
        theme::install(&ctx);
        let value = less.clone();
        follow_with(&ctx, move || value.load(Ordering::SeqCst));
        assert_eq!(times(&ctx), [0.0; 2]);

        let asked = Arc::new(AtomicBool::new(false));
        let repaint = asked.clone();
        ctx.set_request_repaint_callback(move |_| repaint.store(true, Ordering::SeqCst));
        let change = |to| {
            less.store(to, Ordering::SeqCst);
            // While frames are due already, nobody is asked for another one.
            for _ in 0..10 {
                ctx.run_ui(Default::default(), |_| {})
                    .textures_delta
                    .clear();
            }
            asked.store(false, Ordering::SeqCst);
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            // SAFETY: the message carries no object.
            unsafe {
                center.postNotificationName_object(
                    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
                    None,
                );
            }
            assert!(asked.load(Ordering::SeqCst), "the new look is not drawn");
        };
        change(false);
        assert_eq!(times(&ctx), [metrics::MOTION; 2]);
        change(true);
        assert_eq!(times(&ctx), [0.0; 2]);
    }
}
