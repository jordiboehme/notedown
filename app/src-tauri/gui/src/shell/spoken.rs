//! Reads the windows as VoiceOver does: it asks macOS, not egui. For tests only.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSView;
use objc2_foundation::{NSArray, NSString};

/// Deeper than any window of ours, so that a ring in the tree does not hang the test.
const DEEPEST: usize = 40;

/// Something that VoiceOver can go to.
pub struct Element {
    /// In the words of macOS, such as `AXButton`.
    pub role: String,
    /// Its title, else its text.
    pub name: String,
    object: Retained<AnyObject>,
}

impl Element {
    fn new(object: Retained<AnyObject>) -> Self {
        // SAFETY: each object of a tree has these methods of NSAccessibility. The first gives a string or
        // nothing.
        let role: Option<Retained<NSString>> = unsafe { msg_send![&*object, accessibilityRole] };
        // SAFETY: as above.
        let title: Option<Retained<NSString>> = unsafe { msg_send![&*object, accessibilityTitle] };
        // SAFETY: this one can give anything.
        let value: Option<Retained<AnyObject>> = unsafe { msg_send![&*object, accessibilityValue] };
        let value = value.and_then(|value| value.downcast::<NSString>().ok());
        let name = title.or(value).map(|name| name.to_string());
        Self {
            role: role.map(|role| role.to_string()).unwrap_or_default(),
            name: name.unwrap_or_default(),
            object,
        }
    }

    /// Does what VO-Space does. `false` when it is nothing to press.
    pub fn press(&self) -> bool {
        // SAFETY: a method of NSAccessibility without arguments.
        unsafe { msg_send![&*self.object, accessibilityPerformPress] }
    }

    /// The cursor of VoiceOver goes here, and the keyboard with it.
    pub fn focus(&self) {
        // SAFETY: a method of NSAccessibility that takes a boolean.
        unsafe { msg_send![&*self.object, setAccessibilityFocused: true] }
    }
}

/// All that is in `view`, from the top.
pub fn elements(view: &NSView) -> Vec<Element> {
    let mut all = Vec::new();
    add_children(view, 0, &mut all);
    all
}

fn add_children(of: &AnyObject, depth: usize, all: &mut Vec<Element>) {
    if depth == DEEPEST {
        return;
    }
    // SAFETY: a view and each object of its tree have this method. It gives an array or nothing.
    let children: Option<Retained<NSArray>> = unsafe { msg_send![of, accessibilityChildren] };
    for child in children.iter().flatten() {
        let element = Element::new(child);
        let object = element.object.clone();
        all.push(element);
        add_children(&object, depth + 1, all);
    }
}

pub fn find(view: &NSView, name: &str) -> Option<Element> {
    elements(view).into_iter().find(|one| one.name == name)
}

/// Where the keyboard is, as macOS knows it.
pub fn focused(view: &NSView) -> Option<Element> {
    // SAFETY: a method of NSAccessibility that gives an object or nothing.
    let object: Option<Retained<AnyObject>> =
        unsafe { msg_send![view, accessibilityFocusedUIElement] };
    object.map(Element::new)
}
