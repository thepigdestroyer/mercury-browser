// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Notify Me (MD39): watching a page for changes. This is the pure model - the watch list,
//! interval clamping, scheduling, the whitespace-normalised text digest and the change
//! decision. Loading the page (a hidden tab) and showing the notification (W2-20's
//! `Notifier`) come later.
//!
//! Time is a [`Duration`] since an arbitrary start, like the tab-snapshot scheduler: nothing
//! here reads a clock.

use std::time::Duration;

/// The interval a new watch gets when the caller has no better idea.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(30 * 60);
/// The shortest interval a watch may have: a page is not polled faster.
pub const MIN_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// The longest interval a watch may have.
pub const MAX_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// The most watches kept.
pub const MAX_WATCHES: usize = 50;
/// The most page text read for a digest, in bytes.
pub const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Clamps an interval into [`MIN_INTERVAL`]..=[`MAX_INTERVAL`].
pub fn clamp_interval(interval: Duration) -> Duration {
    interval.clamp(MIN_INTERVAL, MAX_INTERVAL)
}

/// Identifies one watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WatchId(pub u64);

/// One watched page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    /// The watch.
    pub id: WatchId,
    /// The page's URL, without credentials.
    pub url: String,
    /// The page's title at the last check.
    pub title: String,
    /// How often it is checked (clamped).
    pub interval: Duration,
    /// When it was last checked; `None` until the first check.
    pub last_checked: Option<Duration>,
    /// The digest of the last reading; `None` until the first check.
    pub last_digest: Option<u64>,
    /// Whether it is checked at all.
    pub enabled: bool,
}

/// A page that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The watch.
    pub id: WatchId,
    /// The page's title.
    pub title: String,
    /// The page's URL.
    pub url: String,
}

/// The watch list. Ids grow from 1 and are never reused.
#[derive(Debug, Default)]
pub struct Watches {
    next_id: u64,
    watches: Vec<Watch>,
}

impl Watches {
    /// No watches.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a watch for `url` with `interval` clamped, due at once. Refuses an empty URL, a
    /// URL already watched (the existing watch stays) and the [`MAX_WATCHES`]th extra.
    pub fn add(&mut self, url: &str, title: &str, interval: Duration) -> Option<WatchId> {
        let url = url.trim();
        if url.is_empty()
            || self.watches.len() >= MAX_WATCHES
            || self.watches.iter().any(|watch| watch.url == url)
        {
            return None;
        }
        self.next_id += 1;
        let id = WatchId(self.next_id);
        self.watches.push(Watch {
            id,
            url: url.to_owned(),
            title: title.trim().to_owned(),
            interval: clamp_interval(interval),
            last_checked: None,
            last_digest: None,
            enabled: true,
        });
        Some(id)
    }

    /// Removes a watch; whether it existed.
    pub fn remove(&mut self, id: WatchId) -> bool {
        let before = self.watches.len();
        self.watches.retain(|watch| watch.id != id);
        self.watches.len() != before
    }

    /// Changes a watch's interval (clamped); false for an unknown id.
    pub fn set_interval(&mut self, id: WatchId, interval: Duration) -> bool {
        let Some(watch) = self.watches.iter_mut().find(|watch| watch.id == id) else {
            return false;
        };
        watch.interval = clamp_interval(interval);
        true
    }

    /// Enables or pauses a watch; false for an unknown id.
    pub fn set_enabled(&mut self, id: WatchId, enabled: bool) -> bool {
        let Some(watch) = self.watches.iter_mut().find(|watch| watch.id == id) else {
            return false;
        };
        watch.enabled = enabled;
        true
    }

    /// One watch.
    pub fn get(&self, id: WatchId) -> Option<&Watch> {
        self.watches.iter().find(|watch| watch.id == id)
    }

    /// Every watch, in the order added.
    pub fn all(&self) -> &[Watch] {
        &self.watches
    }

    /// The watches due at `now` (enabled, and never checked or an interval since), soonest
    /// first, stamping each as checked at `now`. The caller loads them and calls
    /// [`observe`](Self::observe); a load that fails keeps the stamp, so the next try is one
    /// interval away.
    pub fn due(&mut self, now: Duration) -> Vec<WatchId> {
        let mut due = self
            .watches
            .iter()
            .enumerate()
            .filter(|(_, watch)| watch.enabled)
            .filter_map(|(index, watch)| {
                let at = match watch.last_checked {
                    None => Duration::ZERO,
                    Some(last) => last + watch.interval,
                };
                (at <= now).then_some((at, index))
            })
            .collect::<Vec<_>>();
        due.sort();
        due.into_iter()
            .map(|(_, index)| {
                let watch = &mut self.watches[index];
                watch.last_checked = Some(now);
                watch.id
            })
            .collect()
    }

    /// When the next check is due: `Some(Duration::ZERO)` when one was never checked, the
    /// earliest interval end otherwise, `None` with no enabled watch.
    pub fn next_due(&self) -> Option<Duration> {
        self.watches
            .iter()
            .filter(|watch| watch.enabled)
            .map(|watch| match watch.last_checked {
                None => Duration::ZERO,
                Some(last) => last + watch.interval,
            })
            .min()
    }

    /// Records a reading of a watch's text: the first reading is the baseline and reports
    /// nothing; a reading whose digest differs reports the change. False when the watch is
    /// unknown or the text did not change. The title given at the last change is kept.
    pub fn observe(&mut self, id: WatchId, text: &str, now: Duration) -> Option<Change> {
        let digest = Self::digest(text);
        let watch = self.watches.iter_mut().find(|watch| watch.id == id)?;
        watch.last_checked = Some(now);
        if watch.last_digest == Some(digest) {
            return None;
        }
        let was_baseline = watch.last_digest.is_none();
        watch.last_digest = Some(digest);
        if was_baseline {
            return None;
        }
        Some(Change {
            id,
            title: watch.title.clone(),
            url: watch.url.clone(),
        })
    }

    /// The digest of a page's text: whitespace collapsed (any run becomes one space, ends
    /// trimmed) so reformatting is not a change, then FNV-1a 64 over the bytes. At most
    /// [`MAX_TEXT_BYTES`] bytes are read.
    pub fn digest(text: &str) -> u64 {
        let text = cut_bytes(text, MAX_TEXT_BYTES);
        let mut hash = FNV_OFFSET;
        for word in text.split_whitespace() {
            for byte in word.bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
            }
            hash = (hash ^ u64::from(b' ')).wrapping_mul(FNV_PRIME);
        }
        hash
    }
}

/// `text` cut to at most `max` bytes on a char boundary.
fn cut_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn an_interval_is_clamped() {
        assert_eq!(clamp_interval(secs(1)), MIN_INTERVAL);
        assert_eq!(clamp_interval(DEFAULT_INTERVAL), DEFAULT_INTERVAL);
        assert_eq!(clamp_interval(secs(7 * 24 * 60 * 60)), MAX_INTERVAL);
    }

    #[test]
    fn watches_are_added_once_per_url_and_capped() {
        let mut watches = Watches::new();
        let id = watches.add("https://a.test/", " A ", secs(1)).unwrap();
        assert_eq!(watches.get(id).unwrap().interval, MIN_INTERVAL);
        assert_eq!(watches.get(id).unwrap().title, "A");
        assert_eq!(
            watches.add("https://a.test/", "again", DEFAULT_INTERVAL),
            None
        );
        assert_eq!(watches.add("  ", "empty", DEFAULT_INTERVAL), None);
        for n in 1..MAX_WATCHES {
            assert!(
                watches
                    .add(&format!("https://{n}.test/"), "", DEFAULT_INTERVAL)
                    .is_some()
            );
        }
        assert_eq!(watches.all().len(), MAX_WATCHES);
        assert_eq!(
            watches.add("https://one-more.test/", "", DEFAULT_INTERVAL),
            None
        );
        assert!(watches.remove(id));
        assert!(!watches.remove(id));
        assert!(
            watches
                .add("https://a.test/", "back", DEFAULT_INTERVAL)
                .is_some()
        );
    }

    #[test]
    fn a_new_watch_is_due_at_once_then_after_its_interval() {
        let mut watches = Watches::new();
        let id = watches.add("https://a.test/", "A", MIN_INTERVAL).unwrap();
        assert_eq!(watches.next_due(), Some(Duration::ZERO));
        assert_eq!(watches.due(secs(100)), vec![id]);
        assert!(watches.due(secs(100 + 60)).is_empty());
        assert_eq!(watches.next_due(), Some(secs(100) + MIN_INTERVAL));
        assert_eq!(watches.due(secs(100) + MIN_INTERVAL), vec![id]);
        watches.set_interval(id, MAX_INTERVAL);
        assert_eq!(
            watches.next_due(),
            Some(secs(100) + MIN_INTERVAL + MAX_INTERVAL)
        );
        assert!(!watches.set_interval(WatchId(99), MIN_INTERVAL));
    }

    #[test]
    fn due_is_soonest_first_and_skips_disabled_watches() {
        let mut watches = Watches::new();
        let first = watches.add("https://a.test/", "A", MIN_INTERVAL).unwrap();
        let second = watches.add("https://b.test/", "B", MIN_INTERVAL).unwrap();
        assert_eq!(watches.due(secs(0)), vec![first, second]);
        assert!(watches.due(secs(0)).is_empty());
        assert_eq!(watches.due(MIN_INTERVAL), vec![first, second]);
        assert!(watches.set_enabled(second, false));
        assert!(watches.due(2 * MIN_INTERVAL) == vec![first]);
        assert_eq!(watches.next_due(), Some(2 * MIN_INTERVAL + MIN_INTERVAL));
        assert!(watches.set_enabled(second, true));
        assert_eq!(watches.next_due(), Some(2 * MIN_INTERVAL));
        assert!(!watches.set_enabled(WatchId(99), false));
    }

    #[test]
    fn the_first_reading_is_a_baseline_and_reformatting_is_not_a_change() {
        let mut watches = Watches::new();
        let id = watches.add("https://a.test/", "A", MIN_INTERVAL).unwrap();
        assert_eq!(watches.observe(id, "hello   world", secs(0)), None);
        assert_eq!(watches.observe(id, "hello world\n", secs(1)), None);
        let change = watches.observe(id, "hello there", secs(2)).unwrap();
        assert_eq!(
            change,
            Change {
                id,
                title: "A".to_owned(),
                url: "https://a.test/".to_owned()
            }
        );
        assert_eq!(watches.observe(id, "hello there", secs(3)), None);
        assert_eq!(watches.observe(WatchId(99), "x", secs(4)), None);
    }

    #[test]
    fn a_digest_ignores_whitespace_and_reads_a_capped_prefix() {
        assert_eq!(Watches::digest("a b"), Watches::digest(" a\n\tb "));
        assert_ne!(Watches::digest("a b"), Watches::digest("ab"));
        let long = "x".repeat(MAX_TEXT_BYTES + 10);
        assert_eq!(
            Watches::digest(&long),
            Watches::digest(&long[..MAX_TEXT_BYTES])
        );
        assert_eq!(Watches::digest(""), Watches::digest("   "));
    }
}
