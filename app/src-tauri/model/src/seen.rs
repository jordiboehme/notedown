//! A note counts as seen when its text or a page of it was on the screen for one second.

const SECOND: u64 = 1_000;

/// Counts the second. It runs only while the window is visible.
#[derive(Clone, Debug, Default)]
pub struct SeenTimer {
    visible: bool,
    waits: Option<Waits>,
    /// The key and the revision of the text that is on the screen.
    shown: Option<(String, u64)>,
}

#[derive(Clone, Debug)]
struct Waits {
    key: String,
    left_ms: u64,
    /// Since when it counts. `None` while the window is hidden.
    since_ms: Option<u64>,
}

impl SeenTimer {
    pub fn visible(&mut self, visible: bool, now_ms: u64) {
        self.visible = visible;
        let Some(waits) = &mut self.waits else {
            return;
        };
        match waits.since_ms {
            Some(since) if !visible => {
                waits.left_ms = waits.left_ms.saturating_sub(now_ms.saturating_sub(since));
                waits.since_ms = None;
            }
            None if visible => waits.since_ms = Some(now_ms),
            _ => {}
        }
    }

    /// The text of the note with this key is on the screen. The second starts with the first text
    /// and anew with each other `revision`; the same one changes nothing.
    pub fn text_shown(&mut self, key: &str, revision: u64, now_ms: u64) {
        let is_same = |(of, at): &(String, u64)| of == key && *at == revision;
        if self.shown.as_ref().is_some_and(is_same) {
            return;
        }
        self.shown = Some((key.to_owned(), revision));
        self.waits = Some(Waits {
            key: key.to_owned(),
            left_ms: SECOND,
            since_ms: self.visible.then_some(now_ms),
        });
    }

    /// The note was closed.
    pub fn stop(&mut self) {
        self.waits = None;
        self.shown = None;
    }

    /// When to call [`SeenTimer::tick`].
    pub fn due_ms(&self) -> Option<u64> {
        let waits = self.waits.as_ref()?;
        Some(waits.since_ms?.saturating_add(waits.left_ms))
    }

    /// The key of the note that counts as seen now, once.
    pub fn tick(&mut self, now_ms: u64) -> Option<String> {
        let waits = self.waits.as_mut()?;
        let since = waits.since_ms.as_mut()?;
        // The clock of the Mac was set back.
        *since = (*since).min(now_ms);
        if self.due_ms()? > now_ms {
            return None;
        }
        self.waits.take().map(|waits| waits.key)
    }
}
