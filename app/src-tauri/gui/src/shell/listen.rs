//! What macOS tells the app: which window is in front, the end of a sleep, a click in the Dock, and that
//! the app has to end.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
use objc2_app_kit::{
    NSMenuDidBeginTrackingNotification, NSMenuDidEndTrackingNotification, NSWindow,
    NSWindowDidBecomeKeyNotification, NSWindowDidChangeOcclusionStateNotification,
    NSWindowDidResignKeyNotification, NSWindowOcclusionState, NSWorkspace,
    NSWorkspaceDidWakeNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName};

use super::dialogs;
use super::inbox::{Inbox, Message, Window};
use super::state::{LIBRARY_TITLE, SETTINGS_TITLE, SMALL_TITLE};
use super::voice_over;

/// Listens for the rest of the life of the app.
pub fn listen(inbox: &Inbox) {
    let windows = NSNotificationCenter::defaultCenter();
    // SAFETY: the names are of AppKit and never change.
    let (front, back, seen, woke) = unsafe {
        (
            NSWindowDidBecomeKeyNotification,
            NSWindowDidResignKeyNotification,
            NSWindowDidChangeOcclusionStateNotification,
            NSWorkspaceDidWakeNotification,
        )
    };
    let to = inbox.clone();
    observe(&windows, front, move |note| {
        let window = window_of(note);
        if let Some((window, _)) = &window {
            voice_over::focus(window, true);
        }
        to.send(Message::InFront(window.and_then(|(_, one)| one)));
    });
    let to = inbox.clone();
    observe(&windows, back, move |note| {
        let Some((window, one)) = window_of(note) else {
            return;
        };
        voice_over::focus(&window, false);
        if one.is_some() {
            to.send(Message::InFront(None));
        } else if window.title().to_string() == SMALL_TITLE {
            to.send(Message::LostFocus(std::time::Instant::now()));
        }
    });
    let to = inbox.clone();
    observe(&windows, seen, move |note| {
        if let Some((window, Some(one))) = window_of(note) {
            let state = window.occlusionState();
            let is_seen = state.contains(NSWindowOcclusionState::Visible);
            to.send(Message::Seen(one, is_seen));
        }
    });
    // SAFETY: as above.
    let (opens, closes) = unsafe {
        (
            NSMenuDidBeginTrackingNotification,
            NSMenuDidEndTrackingNotification,
        )
    };
    observe(&windows, opens, |note| {
        dialogs::menu_is(note.object().and_then(|menu| menu.downcast().ok()));
    });
    observe(&windows, closes, |_| dialogs::menu_is(None));
    let to = inbox.clone();
    // Only the center of the workspace has it.
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    observe(&workspace, woke, move |_| to.send(Message::Woke));
}

/// The window that the message is about, and which of ours it is.
fn window_of(note: &NSNotification) -> Option<(Retained<NSWindow>, Option<Window>)> {
    let window = note.object()?.downcast::<NSWindow>().ok()?;
    let one = match window.title().to_string().as_str() {
        LIBRARY_TITLE => Some(Window::Library),
        SETTINGS_TITLE => Some(Window::Settings),
        _ => None,
    };
    Some((window, one))
}

fn observe(
    center: &NSNotificationCenter,
    name: &NSNotificationName,
    heard: impl Fn(&NSNotification) + Send + 'static,
) {
    let block = RcBlock::new(move |note: NonNull<NSNotification>| {
        // SAFETY: the center gives a message that lives as long as this call.
        heard(unsafe { note.as_ref() });
    });
    // SAFETY: the block is Send, and without a queue it runs on the thread that posts. The center keeps
    // the block and the observer until somebody removes it, which nobody does.
    unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block);
    }
}

/// The four letters of a code of the Apple events.
const fn code(letters: [u8; 4]) -> u32 {
    u32::from_be_bytes(letters)
}

const CORE_SUITE: u32 = code(*b"aevt");
const QUIT: u32 = code(*b"quit");
const REOPEN: u32 = code(*b"rapp");
/// With it macOS says why the app has to quit: a log out, a restart or a shut down. A quit in the Dock or
/// of another app has none.
const WHY: u32 = code(*b"why?");

pub struct Asked {
    inbox: Inbox,
    end: fn(),
}

define_class!(
    /// Takes the wish to quit and the click in the Dock instead of AppKit, which would end the app
    /// without its question.
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NotedownAppleEvents"]
    #[ivars = Asked]
    pub struct AppleEvents;

    impl AppleEvents {
        // SAFETY: a handler of NSAppleEventManager gets two descriptors and gives nothing.
        #[unsafe(method(quit:reply:))]
        fn quit(&self, event: &AnyObject, _reply: &AnyObject) {
            // SAFETY: the event is an NSAppleEventDescriptor, whose method takes a code of 32 bits.
            let why: Option<Retained<AnyObject>> =
                unsafe { msg_send![event, attributeDescriptorForKeyword: WHY] };
            let asked = self.ivars();
            match why {
                // The Mac waits, and nobody is there for an answer.
                Some(_) => (asked.end)(),
                None => asked.inbox.send(Message::Menu(
                    notedown_app_core::menu_model::QUIT_ID.to_owned(),
                )),
            }
        }

        // SAFETY: as above.
        #[unsafe(method(reopen:reply:))]
        fn reopen(&self, _event: &AnyObject, _reply: &AnyObject) {
            self.ivars().inbox.send(Message::Reopen);
        }
    }
);

impl AppleEvents {
    /// Takes the events from now on, as long as the answer lives. `end` ends the app without a question.
    /// Call it after AppKit has set its own handlers, which it does before the app has started.
    pub fn take(mtm: MainThreadMarker, inbox: Inbox, end: fn()) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Asked { inbox, end });
        // SAFETY: `init` is the initializer of NSObject.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        for (selector, id) in [(sel!(quit:reply:), QUIT), (sel!(reopen:reply:), REOPEN)] {
            // SAFETY: the class is there on each Mac, the handler has both methods with the signature that
            // the manager wants, and the codes have 32 bits. The manager does not keep the handler: the
            // caller does.
            unsafe {
                let manager: Retained<AnyObject> =
                    msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
                let () = msg_send![
                    &*manager,
                    setEventHandler: &*this,
                    andSelector: selector,
                    forEventClass: CORE_SUITE,
                    andEventID: id,
                ];
            }
        }
        this
    }
}

/// Sends one of these events to this app itself, for the scripted run.
#[cfg(feature = "fake")]
pub fn send_to_self(id: Sent) {
    let (id, why) = match id {
        Sent::Reopen => (REOPEN, None),
        Sent::Quit => (QUIT, None),
        Sent::ShutDown => (QUIT, Some(code(*b"shut"))),
    };
    let any = -1_i16;
    let no_reply = 1_usize;
    // SAFETY: all methods are of NSAppleEventDescriptor, with their numbers in the size that they want. The
    // error may be missing.
    unsafe {
        let class = class!(NSAppleEventDescriptor);
        let own: Retained<AnyObject> = msg_send![class, currentProcessDescriptor];
        let event: Retained<AnyObject> = msg_send![
            class,
            appleEventWithEventClass: CORE_SUITE,
            eventID: id,
            targetDescriptor: &*own,
            returnID: any,
            transactionID: 0_i32,
        ];
        if let Some(why) = why {
            let why: Retained<AnyObject> = msg_send![class, descriptorWithEnumCode: why];
            let () = msg_send![&*event, setAttributeDescriptor: &*why, forKeyword: WHY];
        }
        let _: Option<Retained<AnyObject>> = msg_send![
            &*event,
            sendEventWithOptions: no_reply,
            timeout: std::time::Duration::from_secs(1).as_secs_f64(),
            error: std::ptr::null_mut::<*mut AnyObject>(),
        ];
    }
}

#[cfg(feature = "fake")]
#[derive(Clone, Copy)]
pub enum Sent {
    Reopen,
    Quit,
    ShutDown,
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use objc2_app_kit::NSWorkspaceWillSleepNotification;

    use super::*;

    /// In a center of its own, so nobody else hears of it.
    #[test]
    fn each_wake_of_the_mac_is_heard_and_nothing_else() {
        static WAKES: AtomicUsize = AtomicUsize::new(0);
        let center = NSNotificationCenter::new();
        // SAFETY: the names are of AppKit, and there is no object.
        unsafe {
            observe(&center, NSWorkspaceDidWakeNotification, |_| {
                WAKES.fetch_add(1, Ordering::SeqCst);
            });
            center.postNotificationName_object(NSWorkspaceWillSleepNotification, None);
            assert_eq!(WAKES.load(Ordering::SeqCst), 0);
            center.postNotificationName_object(NSWorkspaceDidWakeNotification, None);
            center.postNotificationName_object(NSWorkspaceDidWakeNotification, None);
        }
        assert_eq!(WAKES.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_codes_are_those_of_apple() {
        assert_eq!(QUIT, 0x7175_6974);
        assert_eq!(WHY, 0x7768_793F);
    }
}
