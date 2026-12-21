//! Decides when a track counts as played (play count, last played, later Last.fm scrobbles).
//!
//! Rule (Last.fm): the track is longer than 30 s and has been listened to for half its length
//! or 4 minutes, whichever comes first. Listening time is accumulated, so seeking forward does
//! not count as listening.

const MIN_TRACK_MS: u64 = 30_000;
const MAX_THRESHOLD_MS: u64 = 4 * 60_000;

/// Listening time needed for `duration_ms`, or `None` if the track is too short to count.
pub fn play_threshold_ms(duration_ms: u64) -> Option<u64> {
    (duration_ms > MIN_TRACK_MS).then(|| (duration_ms / 2).min(MAX_THRESHOLD_MS))
}

#[derive(Debug, Default)]
pub struct PlayTracker {
    track_id: Option<i64>,
    threshold_ms: Option<u64>,
    listened_ms: u64,
    counted: bool,
    /// Unix time the track started, reported with the play.
    pub started_at: i64,
}

impl PlayTracker {
    /// A track starts from the beginning (new track, next/previous, replay).
    pub fn start(&mut self, track_id: i64, duration_ms: u64, now: i64) {
        *self = Self { track_id: Some(track_id), threshold_ms: play_threshold_ms(duration_ms), started_at: now, ..Default::default() };
    }

    pub fn track_id(&self) -> Option<i64> {
        self.track_id
    }

    /// The user moves on ("Next") from the current track: its id if it had not counted as played
    /// yet, so it counts as skipped. Only once per start.
    pub fn skipped(&mut self) -> Option<i64> {
        let id = self.track_id.filter(|_| !self.counted)?;
        self.counted = true;
        Some(id)
    }

    /// Adds listening time. Returns the track id exactly once, when it becomes "played".
    pub fn listened(&mut self, ms: u64) -> Option<i64> {
        let (Some(id), Some(threshold)) = (self.track_id, self.threshold_ms) else { return None };
        self.listened_ms += ms;
        if !self.counted && self.listened_ms >= threshold {
            self.counted = true;
            return Some(id);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_is_half_or_four_minutes() {
        assert_eq!(play_threshold_ms(30_000), None); // not longer than 30 s
        assert_eq!(play_threshold_ms(31_000), Some(15_500));
        assert_eq!(play_threshold_ms(200_000), Some(100_000));
        assert_eq!(play_threshold_ms(480_000), Some(240_000)); // exactly 4 min either way
        assert_eq!(play_threshold_ms(3_600_000), Some(240_000));
    }

    #[test]
    fn counts_once_after_enough_listening() {
        let mut t = PlayTracker::default();
        t.start(7, 200_000, 1000);
        assert_eq!(t.listened(60_000), None);
        assert_eq!(t.listened(39_999), None);
        assert_eq!(t.listened(1), Some(7));
        assert_eq!(t.listened(50_000), None);
        // Starting again (replay) can count again.
        t.start(7, 200_000, 2000);
        assert_eq!(t.listened(100_000), Some(7));
    }

    #[test]
    fn skip_only_before_the_play_counts() {
        let mut t = PlayTracker::default();
        assert_eq!(t.skipped(), None);
        t.start(3, 200_000, 0);
        assert_eq!(t.listened(10_000), None);
        assert_eq!(t.skipped(), Some(3));
        assert_eq!(t.skipped(), None);
        // A track that already counted as played is not skipped.
        t.start(4, 200_000, 0);
        assert_eq!(t.listened(100_000), Some(4));
        assert_eq!(t.skipped(), None);
    }

    #[test]
    fn short_tracks_never_count() {
        let mut t = PlayTracker::default();
        t.start(1, 25_000, 0);
        assert_eq!(t.listened(25_000), None);
        assert_eq!(PlayTracker::default().listened(1_000_000), None);
    }
}
