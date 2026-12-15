//! **The start-up hold**: the window's first frame waits until Home has what it will show.
//!
//! The television shows the app's splash (its logo, `pkg/splash.png`) until the app presents a frame. Home used to be
//! presented at once and then rebuilt as the server's shelves, the albums row and the On Now row arrived one after the
//! other, which showed as content that refreshed under the viewer. The first present now waits until all of it has
//! answered (or until [`MAX_MS`], or until it is clear Home has nothing to wait for), so the splash stays up and Home
//! arrives complete, fading in (its arrival animation).
//!
//! While it holds, the app presents its own splash over the page (`splash.rs`: the same picture, with pulsing dots), so the
//! wait shows work in progress; when it lets go the splash fades away over Home ([`FADE_MS`]).
//!
//! This file is the timeline; `run.rs` asks it every frame and draws the splash.

/// The longest the splash is kept. A slow or unreachable server must not hold the television on a logo.
pub(crate) const MAX_MS: u64 = 6_000;
/// When Home's first read of the server has not even begun by now, there is nothing to wait for (no server is signed in
/// yet; the sign-in page is what comes next).
pub(crate) const NOT_ASKED_MS: u64 = 1_500;
/// How long the splash takes to fade away over Home once the hold lets go.
pub(crate) const FADE_MS: u64 = 500;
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
    /// The clock when the hold let go.
    released_at: Option<u64>,
    /// A hold that never stood (the simulator's scripted runs, the test rigs): no splash either.
    off: bool,
}

impl StartupHold {
    pub(crate) const fn new() -> Self { Self { began: None, steady: 0, released_at: None, off: false } }

    /// Is the first frame still to be withheld at `now_ms`? Once it answers `false` it never answers `true` again.
    pub(crate) fn holding(&mut self, now_ms: u64, answers: Answers) -> bool {
        if self.released_at.is_some() { return false; }
        let began = *self.began.get_or_insert(now_ms);
        let waited = now_ms.saturating_sub(began);
        self.steady = if answers.complete() { self.steady + 1 } else { 0 };
        let done = self.steady >= STEADY_FRAMES
            || waited >= MAX_MS
            || (!answers.hubs_asked && waited >= NOT_ASKED_MS);
        if done { self.released_at = Some(now_ms); }
        !done
    }

    /// A hold that has already let go: the test rigs, whose frames are all wanted at once.
    #[cfg(any(feature = "hostsim", all(test, feature = "play-feed")))]
    pub(crate) const fn off() -> Self { Self { began: None, steady: 0, released_at: Some(0), off: true } }

    /// Has the hold let go (the first frame may be shown)?
    pub(crate) fn released(&self) -> bool { self.released_at.is_some() }

    /// Is the splash standing whole over the page, so that the page need not be drawn at all? (Drawing Home under it on
    /// every frame was what made the dots jerky on the TV.)
    pub(crate) fn covering(&self) -> bool { !self.off && self.released_at.is_none() }

    /// The splash's opacity at `now_ms`: 1 while the hold stands, then easing to 0 over [`FADE_MS`], `None` once it is gone
    /// (and for a hold that never stood).
    pub(crate) fn overlay(&self, now_ms: u64) -> Option<f32> {
        if self.off { return None; }
        let Some(at) = self.released_at else { return Some(1.0) };
        let t = now_ms.saturating_sub(at) as f32 / FADE_MS as f32;
        if t >= 1.0 { return None; }
        let ease = t * t * (3.0 - 2.0 * t);
        Some(1.0 - ease)
    }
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
    fn the_splash_stands_through_the_hold_and_fades_over_the_fade_then_goes() {
        let mut hold = StartupHold::new();
        assert_eq!(hold.overlay(0), Some(1.0), "up from the first frame");
        for t in [0, 16] { assert!(hold.holding(t, ALL)); }
        assert!(!hold.holding(48, ALL), "released at 48");
        assert_eq!(hold.overlay(48), Some(1.0), "the fade starts whole");
        let mid = hold.overlay(48 + FADE_MS / 2).unwrap();
        assert!((mid - 0.5).abs() < 0.01, "half way is half: {mid}");
        assert!(hold.overlay(48 + FADE_MS - 1).unwrap() < 0.01);
        assert_eq!(hold.overlay(48 + FADE_MS), None, "then it is gone");
        let mut prev = 1.0;
        for t in 0..=FADE_MS { let a = hold.overlay(48 + t).unwrap_or(0.0); assert!(a <= prev + 1e-6, "never brightens"); prev = a; }
    }

    #[test]
    fn the_page_is_not_drawn_under_a_standing_splash_only() {
        let mut hold = StartupHold::new();
        assert!(hold.covering());
        assert!(!hold.holding(0, ALL) || hold.covering());
        while hold.holding(16, ALL) {}
        assert!(!hold.covering(), "a fading splash lets the page show through");
        assert!(!StartupHold::off().covering());
    }

    #[test]
    fn an_off_hold_never_shows_a_splash() {
        assert_eq!(StartupHold::off().overlay(0), None);
        assert_eq!(StartupHold::off().overlay(10_000), None);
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
