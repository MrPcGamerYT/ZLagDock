//! Who wants a background producer (the system sampler, the audio levels): per subscriber
//! (any stable name) and subscription id, so a
//! reloaded page (`forget`) or a gone subscriber (`bus::alive`, pruned) can't keep one running.
//! The producer runs while the list isn't empty.
use std::sync::Mutex;

pub struct Watchers<T> {
    /// (subscriber, id, what it asked for), and whether the producer runs.
    inner: Mutex<(Vec<(String, u32, T)>, bool)>,
}

impl<T: Clone> Watchers<T> {
    pub const fn new() -> Self {
        Self { inner: Mutex::new((Vec::new(), false)) }
    }
    /// Adds (or updates) a watcher. True: the producer isn't running, the caller starts it.
    pub fn add(&self, label: &str, id: u32, want: T) -> bool {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.0.retain(|w| !(w.0 == label && w.1 == id));
        g.0.push((label.into(), id, want));
        !std::mem::replace(&mut g.1, true)
    }
    pub fn remove(&self, label: &str, id: u32) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).0.retain(|w| !(w.0 == label && w.1 == id));
    }
    /// A page (re)loads: its old subscriptions are gone with it.
    pub fn forget(&self, label: &str) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).0.retain(|w| w.0 != label);
    }
    /// The current watchers, minus those whose subscriber is gone.
    pub fn list(&self) -> Vec<(String, u32, T)> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.0.retain(|w| crate::bus::alive(&w.0));
        g.0.clone()
    }
    /// For the producer: true (and marked stopped, so the next `add` restarts it) if nobody's left.
    pub fn done(&self) -> bool {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.0.is_empty() {
            g.1 = false;
        }
        !g.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn starts_once_and_stops_when_empty() {
        let w = Watchers::<u32>::new();
        assert!(w.add("dock", 1, 30)); // caller starts the producer
        assert!(!w.add("dock", 2, 10)); // already running
        assert!(!w.done());
        w.remove("dock", 1);
        assert!(!w.done());
        w.forget("dock");
        assert!(w.done()); // producer exits...
        assert!(w.add("settings", 1, 10)); // ...and the next watcher restarts it
    }
}
