//! **The start-up hold**: the window's first frame waits until Home has what it will show.
//!
//! The television shows the app's splash (its logo, `pkg/splash.png`) until the app presents a frame. Home used to be
//! presented at once and then rebuilt as the server's shelves, the albums row and the On Now row arrived one after the
//! other, which showed as content that refreshed under the viewer. The first present now waits until all of it has
//! answered (or until [`MAX_MS`], or until it is clear Home has nothing to wait for), so the splash stays up and Home
//! arrives complete, fading in (its arrival animation).
//!
//! This is only the decision; `run.rs` asks it before taking the frame's damage, so a held frame loses none.

/// The longest the splash is kept. A slow or unreachable server must not hold the television on a logo.
pub(crate) const MAX_MS: u64 = 6_000;
/// When Home's first read of the server has not even begun by now, there is nothing to wait for (no server is signed in
/// yet; the sign-in page is what comes next).
pub(crate) const NOT_ASKED_MS: u64 = 1_500;
/// Frames the answers must all stand for before the frame is shown: the rows they make are built on the frame after.
const STEADY_FRAMES: u32 = 3;

/// What Home waits for, as the app reports it this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Answers {
    /// Home's first read of the server has begun.
    pub hubs_asked: bool,
    /// The shelves are on Home.
    pub hubs_landed: bool,
    /// The albums row is decided (no music, a failure, or the newest albums are in).
    pub music_settled: bool,
    /// The On Now row is decided (the guide answered, or the last run's copy is up).
    pub live_settled: bool,
}

impl Answers {
    fn complete(self) -> bool { self.hubs_landed && self.music_settled && self.live_settled }
}

#[derive(Debug, Default)]
pub(crate) struct StartupHold {
    /// The clock at the first frame asked about.
    began: Option<u64>,
    steady: u32,
    released: bool,
}

impl StartupHold {
    pub(crate) const fn new() -> Self { Self { began: None, steady: 0, released: false } }

    /// Is the first frame still to be withheld at `now_ms`? Once it answers `false` it never answers `true` again.
    pub(crate) fn holding(&mut self, now_ms: u64, answers: Answers) -> bool {
        if self.released { return false; }
        let began = *self.began.get_or_insert(now_ms);
        let waited = now_ms.saturating_sub(began);
        self.steady = if answers.complete() { self.steady + 1 } else { 0 };
        let done = self.steady >= STEADY_FRAMES
            || waited >= MAX_MS
            || (!answers.hubs_asked && waited >= NOT_ASKED_MS);
        if done { self.released = true; }
        !done
    }

    /// A hold that has already let go: the test rigs, whose frames are all wanted at once.
    #[cfg(all(test, feature = "hostsim", feature = "play-feed"))]
    pub(crate) const fn off() -> Self { Self { began: None, steady: 0, released: true } }

    /// Has the hold let go (the first frame may be shown)?
    pub(crate) fn released(&self) -> bool { self.released }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Answers = Answers { hubs_asked: true, hubs_landed: true, music_settled: true, live_settled: true };

    #[test]
    fn the_first_frame_waits_for_every_answer_and_then_for_them_to_stand() {
        let mut hold = StartupHold::new();
        let mut now = 0;
        let partial = Answers { hubs_asked: true, hubs_landed: true, music_settled: false, live_settled: true };
        for _ in 0..100 { now += 16; assert!(hold.holding(now, partial), "the albums row is not decided: the splash stays"); }
        assert!(hold.holding(now + 16, ALL) && hold.holding(now + 32, ALL), "the answers must stand for a few frames");
        assert!(!hold.holding(now + 48, ALL), "then the frame is shown");
        assert!(hold.released());
        assert!(!hold.holding(now + 64, partial), "and never held again");
    }

    #[test]
    fn an_answer_that_leaves_again_restarts_the_count() {
        let mut hold = StartupHold::new();
        let none = Answers { hubs_asked: true, ..Default::default() };
        assert!(hold.holding(0, ALL) && hold.holding(16, ALL));
        assert!(hold.holding(32, none), "an answer withdrawn resets the steady count");
        assert!(hold.holding(48, ALL) && hold.holding(64, ALL));
        assert!(!hold.holding(80, ALL));
    }

    #[test]
    fn a_server_that_never_answers_holds_the_splash_for_the_cap_and_no_longer() {
        let mut hold = StartupHold::new();
        let asked = Answers { hubs_asked: true, ..Default::default() };
        assert!(hold.holding(0, asked));
        assert!(hold.holding(MAX_MS - 1, asked));
        assert!(!hold.holding(MAX_MS, asked));
    }

    #[test]
    fn nothing_to_wait_for_without_a_server_is_not_waited_for() {
        let mut hold = StartupHold::new();
        assert!(hold.holding(0, Answers::default()));
        assert!(hold.holding(NOT_ASKED_MS - 1, Answers::default()));
        assert!(!hold.holding(NOT_ASKED_MS, Answers::default()), "no first read ever began: show the sign-in");
    }
}
