//! **The start-up hold**: the window's first frame waits until Home has what it will show.
//!
//! The television shows the app's splash (its logo, `pkg/splash.png`) until the app presents a frame. Home used to be
//! presented at once and then rebuilt as the server's shelves, the albums row and the On Now row arrived one after the
//! other, which showed as content that refreshed under the viewer. The first present now waits until all of it has
//! answered (or until [`MAX_MS`], or until it is clear Home has nothing to wait for), so the splash stays up and Home
//! arrives complete, fading in (its arrival animation).
//!
//! The pictures are the one thing the answers cannot cover: Home asks for them only when it is DRAWN, at their real
//! places, and they are uploaded only by a drawn frame. So once the answers stand the hold goes to [`Phase::Warm`]:
//! frames are drawn, so the art is requested and uploaded, but not swapped, so the splash stays up until the hero
//! backdrop and the first row's posters are in (or [`ART_MAX_MS`] passes).
//!
//! This is only the decision; `run.rs` asks it before taking the frame's damage, so a held frame loses none.

/// The longest the splash is kept. A slow or unreachable server must not hold the television on a logo.
pub(crate) const MAX_MS: u64 = 6_000;
/// When Home's first read of the server has not even begun by now, there is nothing to wait for (no server is signed in
/// yet; the sign-in page is what comes next).
pub(crate) const NOT_ASKED_MS: u64 = 1_500;
/// Frames the answers must all stand for before the frame is shown: the rows they make are built on the frame after.
const STEADY_FRAMES: u32 = 3;
/// The longest the splash is kept for the PICTURES once everything else has answered. The art is mostly on the
/// television's disk, so this is a few hundred ms in practice; a slow server must not hold the logo for its posters.
pub(crate) const ART_MAX_MS: u64 = 800;
/// The longest the first frame waits for the launch's foreground edge (`run.rs`'s `LIFECYCLE: foreground`) before
/// assuming none is coming. Handling it re-acquires the window and drops every loaded texture, so a frame shown ahead
/// of it is shown again, empty, a moment later.
pub(crate) const FOREGROUND_MS: u64 = 2500;
/// Unseen frames drawn before the art may be called in: the first ones are what ask for it, and a source that has
/// not been asked reports itself idle.
const WARM_MIN_FRAMES: u32 = 3;
/// Consecutive unseen frames the art must stand settled for (the art is measured by what the frame DREW, so a few frames are a reliable signal). A card's request can be deferred on the first drawn frame
/// and made on a later one, which leaves the source briefly idle in between; a run of quiet frames is what "in" means.
const WARM_SETTLED_FRAMES: u32 = 3;

/// What the window does with this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Draw nothing: the answers are still coming.
    Hold,
    /// Draw, upload and ask for the pictures, but do not swap: the splash stays up.
    Warm,
    /// Show it.
    Show,
}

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
    /// Every picture the drawn frames asked for is in (nothing left to fetch, decode or upload).
    pub art_settled: bool,
    /// The launch's foreground edge has been handled (the window is the one the pictures were uploaded for).
    pub foreground: bool,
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
    /// The clock when the answers first stood and the unseen frames began.
    warm_began: Option<u64>,
    /// Unseen frames drawn so far.
    warm_frames: u32,
    /// Consecutive unseen frames the art has been settled for.
    warm_settled: u32,
    /// Consecutive frames the shelves have been in.
    hubs_steady: u32,
    /// The clock when every answer first stood: the art cap runs from here.
    done_began: Option<u64>,
}

impl StartupHold {
    pub(crate) const fn new() -> Self { Self { began: None, steady: 0, released: false, warm_began: None, warm_frames: 0, warm_settled: 0, hubs_steady: 0, done_began: None } }

    /// How the hold went, for the events log: ms since the first frame was asked, unseen frames drawn, and the longest run of
    /// settled ones.
    pub(crate) fn summary(&self, now_ms: u64) -> String {
        let waited = self.began.map_or(0, |b| now_ms.saturating_sub(b));
        let warm = self.warm_began.map_or(0, |b| now_ms.saturating_sub(b));
        format!("{waited} ms, {} unseen frames over {warm} ms, art settled for {}", self.warm_frames, self.warm_settled)
    }

    /// Is the first frame still to be withheld at `now_ms`? Once it answers `false` it never answers `true` again.
    #[cfg(test)]
    pub(crate) fn holding(&mut self, now_ms: u64, answers: Answers) -> bool {
        self.phase(now_ms, answers) != Phase::Show
    }

    /// What to do with this frame: nothing, draw it unseen, or show it. Once it answers [`Phase::Show`] it never
    /// answers anything else again.
    pub(crate) fn phase(&mut self, now_ms: u64, answers: Answers) -> Phase {
        if self.released { return Phase::Show; }
        let began = *self.began.get_or_insert(now_ms);
        let waited = now_ms.saturating_sub(began);
        // The edge that follows a launch drops the textures: the first frame is shown after it, not before.
        let foreground = answers.foreground || waited >= FOREGROUND_MS;
        self.steady = if answers.complete() && foreground { self.steady + 1 } else { 0 };
        self.hubs_steady = if answers.hubs_landed { self.hubs_steady + 1 } else { 0 };
        if self.hubs_steady >= STEADY_FRAMES {
            // The shelves are in: draw, unseen, so their pictures load while the other rows decide.
            self.warm_began.get_or_insert(now_ms);
            self.warm_frames += 1;
            self.warm_settled = if answers.art_settled { self.warm_settled + 1 } else { 0 };
            if self.steady >= STEADY_FRAMES {
                // …and once every row has answered, show it when the pictures are in (or the art cap passes).
                let done = *self.done_began.get_or_insert(now_ms);
                let in_time = now_ms.saturating_sub(done) < ART_MAX_MS;
                if (self.warm_frames >= WARM_MIN_FRAMES && self.warm_settled >= WARM_SETTLED_FRAMES) || !in_time {
                    self.released = true;
                    return Phase::Show;
                }
            } else {
                self.done_began = None;
                if waited >= MAX_MS { self.released = true; return Phase::Show; }
            }
            return Phase::Warm;
        }
        self.warm_began = None;
        self.warm_frames = 0;
        self.warm_settled = 0;
        self.done_began = None;
        let done = waited >= MAX_MS || (!answers.hubs_asked && waited >= NOT_ASKED_MS);
        if done { self.released = true; return Phase::Show; }
        Phase::Hold
    }

    /// A hold that has already let go: the test rigs, whose frames are all wanted at once.
    #[cfg(all(test, feature = "hostsim", feature = "play-feed"))]
    pub(crate) const fn off() -> Self { Self { began: None, steady: 0, released: true, warm_began: None, warm_frames: 0, warm_settled: 0, hubs_steady: 0, done_began: None } }

    /// Has the hold let go (the first frame may be shown)?
    pub(crate) fn released(&self) -> bool { self.released }
}

static FOREGROUND_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The launch's foreground edge was handled: the window was re-acquired, and what was uploaded before it is gone.
pub(crate) fn note_foreground() { FOREGROUND_SEEN.store(true, std::sync::atomic::Ordering::Relaxed); }

static KICKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// True once, and only while no foreground edge has been seen: the caller presents one blank frame to provoke the edge.
pub(crate) fn take_kick() -> bool { !foreground_seen() && !KICKED.swap(true, std::sync::atomic::Ordering::Relaxed) }

/// Has [`note_foreground`] been called?
pub(crate) fn foreground_seen() -> bool { FOREGROUND_SEEN.load(std::sync::atomic::Ordering::Relaxed) }

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Answers = Answers { hubs_asked: true, hubs_landed: true, music_settled: true, live_settled: true, art_settled: true, foreground: true };

    #[test]
    fn the_first_frame_waits_for_every_answer_and_then_for_them_to_stand() {
        let mut hold = StartupHold::new();
        let mut now = 0;
        let partial = Answers { hubs_asked: true, hubs_landed: true, music_settled: false, live_settled: true, art_settled: true, foreground: true };
        for _ in 0..100 { now += 16; assert!(hold.holding(now, partial), "the albums row is not decided: the splash stays"); }
        assert!(hold.holding(now + 16, ALL) && hold.holding(now + 32, ALL), "the answers must stand for a few frames");
        // the pictures had the whole wait to load, so the frame is shown as the answers stand
        assert!(!hold.holding(now + 48, ALL), "then the frame is shown");
        assert!(hold.released());
        assert!(!hold.holding(now + 64, partial), "and never held again");
    }


    /// Everything but the art has answered: the frames are drawn (so the pictures are requested at
    /// their real places and uploaded) but not shown.
    const ART_PENDING: Answers = Answers { art_settled: false, ..ALL };

    #[test]
    fn once_the_answers_stand_the_hold_draws_unseen_frames_until_the_art_is_in() {
        let mut hold = StartupHold::new();
        let mut now = 0;
        let mut phases = Vec::new();
        for _ in 0..4 { now += 16; phases.push(hold.phase(now, ART_PENDING)); }
        assert_eq!(&phases[..2], &[Phase::Hold, Phase::Hold], "the answers must stand first");
        assert!(phases[2..].iter().all(|p| *p == Phase::Warm), "then frames are drawn but not shown: {phases:?}");
        assert!(!hold.released());
        // the art arrives: the frame is shown, and never withheld again
        for _ in 0..(WARM_SETTLED_FRAMES - 1) { now += 16; assert_eq!(hold.phase(now, ALL), Phase::Warm); }
        now += 16;
        assert_eq!(hold.phase(now, ALL), Phase::Show);
        assert!(hold.released());
        assert_eq!(hold.phase(now + 16, ART_PENDING), Phase::Show);
    }

    #[test]
    fn the_art_starts_loading_as_soon_as_the_shelves_land_not_after_the_last_row() {
        // The pictures take most of a second to arrive; the albums and On Now rows only decide what sits further down.
        // Drawing unseen frames once the shelves have stood overlaps the two waits.
        let mut hold = StartupHold::new();
        let hubs_only = Answers { hubs_asked: true, hubs_landed: true, music_settled: false, live_settled: false, art_settled: true, foreground: true };
        let mut now = 0;
        let mut phases = Vec::new();
        for _ in 0..8 { now += 16; phases.push(hold.phase(now, hubs_only)); }
        assert_eq!(&phases[..2], &[Phase::Hold, Phase::Hold], "the shelves must stand first");
        assert!(phases[2..].iter().all(|p| *p == Phase::Warm), "then frames are drawn unseen: {phases:?}");
        assert!(!hold.released(), "but nothing is shown until every row has answered");
        // the late rows answer; the art has had all that time and is settled, so the frame is shown at once
        let mut shown = None;
        for i in 0..STEADY_FRAMES + 2 {
            now += 16;
            if hold.phase(now, ALL) == Phase::Show { shown = Some(i); break; }
        }
        assert!(shown.is_some_and(|i| i < STEADY_FRAMES), "shown as the answers stand, with no extra wait for art already in: {shown:?}");
    }

    #[test]
    fn the_art_cap_runs_from_the_last_answer_not_from_the_first_unseen_frame() {
        let mut hold = StartupHold::new();
        let hubs_only = Answers { hubs_asked: true, hubs_landed: true, art_settled: false, ..Default::default() };
        let mut now = 0;
        while now < ART_MAX_MS * 2 { now += 16; assert_ne!(hold.phase(now, hubs_only), Phase::Show, "still waiting on the other rows"); }
        let late = Answers { art_settled: false, ..ALL };
        for _ in 0..STEADY_FRAMES - 1 { now += 16; assert_eq!(hold.phase(now, late), Phase::Warm); }
        now += 16;
        assert_eq!(hold.phase(now, late), Phase::Warm, "the art still gets its time once the last answer is in");
        assert_eq!(hold.phase(now + ART_MAX_MS, late), Phase::Show);
    }

    #[test]
    fn the_first_frame_waits_for_the_launch_foreground_edge_which_throws_the_pictures_away() {
        // webOS delivers "foreground" after the first frames; handling it re-acquires the window and drops every loaded
        // texture, so a frame shown before it is shown again, empty, a moment later.
        let mut hold = StartupHold::new();
        let not_yet = Answers { foreground: false, ..ALL };
        let mut now = 0;
        for _ in 0..40 { now += 16; assert_ne!(hold.phase(now, not_yet), Phase::Show, "everything else is in, but the foreground edge is not: {now} ms"); }
        let mut shown_after = 0;
        for i in 1..=STEADY_FRAMES + 1 { now += 16; if hold.phase(now, ALL) == Phase::Show { shown_after = i; break; } }
        assert!(shown_after > 0 && shown_after <= STEADY_FRAMES, "the edge arrived and the art stood: shown as the answers stand ({shown_after})");
    }

    #[test]
    fn a_launch_that_never_gets_a_foreground_edge_is_shown_after_the_foreground_wait() {
        let mut hold = StartupHold::new();
        let not_yet = Answers { foreground: false, ..ALL };
        let mut now = 0;
        while now < FOREGROUND_MS { assert_ne!(hold.phase(now, not_yet), Phase::Show); now += 16; }
        let mut shown = false;
        for _ in 0..6 { now += 16; if hold.phase(now, not_yet) == Phase::Show { shown = true; break; } }
        assert!(shown, "no edge is coming: do not hold the logo for it");
    }

    #[test]
    fn a_gap_in_the_art_queue_is_not_the_art_being_in() {
        // A poster whose request the source deferred (its card placement unknown on the first drawn frame) leaves the
        // source idle for a frame before it is asked for again. One idle frame must not release the splash.
        let mut hold = StartupHold::new();
        let mut now = 0;
        for _ in 0..3 { now += 16; hold.phase(now, ART_PENDING); }
        for _ in 0..(WARM_SETTLED_FRAMES - 1) { now += 16; assert_eq!(hold.phase(now, ALL), Phase::Warm, "settled for a frame is not enough"); }
        now += 16;
        assert_eq!(hold.phase(now, ART_PENDING), Phase::Warm, "the art stirred again: the count restarts");
        let mut shown_after = 0;
        loop {
            now += 16; shown_after += 1;
            if hold.phase(now, ALL) == Phase::Show { break; }
            assert!(shown_after < 100);
        }
        assert!(shown_after >= WARM_SETTLED_FRAMES, "the art must stand settled for {WARM_SETTLED_FRAMES} frames: {shown_after}");
    }

    #[test]
    fn art_that_never_arrives_holds_the_frame_for_the_art_cap_and_no_longer() {
        let mut hold = StartupHold::new();
        for t in 0..3 { hold.phase(t * 16, ART_PENDING); }
        let began = 2 * 16;
        assert_eq!(hold.phase(began + ART_MAX_MS - 1, ART_PENDING), Phase::Warm);
        assert_eq!(hold.phase(began + ART_MAX_MS, ART_PENDING), Phase::Show);
    }

    #[test]
    fn the_first_frames_are_drawn_unseen_even_when_the_art_is_already_in() {
        let mut hold = StartupHold::new();
        let seen: Vec<_> = (0..4).map(|i| hold.phase(i * 16, ALL)).collect();
        assert_eq!(seen[..2], [Phase::Hold, Phase::Hold]);
        assert_eq!(seen[2], Phase::Warm, "at least a few drawn frames must have asked for the art first");
    }

    #[test]
    fn an_answer_that_leaves_again_restarts_the_count() {
        let mut hold = StartupHold::new();
        let none = Answers { hubs_asked: true, ..Default::default() };
        assert!(hold.holding(0, ALL) && hold.holding(16, ALL));
        assert!(hold.holding(32, none), "an answer withdrawn resets the steady count");
        assert!(hold.holding(48, ALL) && hold.holding(64, ALL));
        for i in 0..(WARM_SETTLED_FRAMES - 1) { assert!(hold.holding(80 + 16 * i as u64, ALL), "unseen frames ask for the art"); }
        assert!(!hold.holding(80 + 16 * WARM_SETTLED_FRAMES as u64, ALL));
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
