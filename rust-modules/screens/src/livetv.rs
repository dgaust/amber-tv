//! Amber: the Live TV guide - the official app's Guide tab.
//!
//! A details panel for the focused programme at the top; under it a time ruler in half hours and
//! one row per channel (number and name on the left, its programmes along the time axis). The
//! focused programme is a white plate; what has already aired of a programme is dimmed. Up/Down
//! move between channels keeping the time, Left/Right between programmes; Left from the earliest
//! one goes to the sidebar. OK on a programme that is on now tunes its channel and plays it; on one that is on
//! later it opens the recording page ([`record`]), a view inside this page. REC, INFO or a held OK opens it for either.
//!
//! The page owns no data: the application hands it a snapshot (`LiveTvScreen::input`) - the
//! channels with their programmes and the wall clock - and the page asks for a tune with
//! [`LiveTvOut::Tune`].

use crate::registry::{AppFx, ContentLike};
use plx_machine::machine::{
    Canon, Cx, Delivery, Edge, Effects, Enter, EntryId, FocusKey, FocusTarget, Fx, GroupId, Handled, InputKind, InstanceId, Key,
    LogicalState, Machine, MachineId,
};
use plx_machine::present::Provenance;
use plx_ui::screen::{
    At, AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, FocusSource, Focusable, GroupKind, GroupSpec, HitSource,
    Placed, RenderStrategy, Screen, ScreenEvent, Seat, Step,
};
use plx_ui::page_header::{HeaderItem, HeaderSwap, PageHeader, PageHeaderSpec};
use plx_ui::widgets::{CtlPop, TabStrip};
use plx_ui::{theme, Painter, Rect};
use std::ffi::CString;

mod record;
pub use record::{RecordAiring, RecordChoice, RecordForm, RecordOption, RecordSubject, LIBRARY};
use record::{Outcome, RecordView};

/// One airing, as the page draws it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveSlot {
    pub begins: i64,
    pub ends: i64,
    pub title: String,
    pub subtitle: String,
    /// "S4 E3 · 22m · M" - composed by the application.
    pub meta: String,
    pub summary: String,
    /// Landscape art for the details panel, else a poster; a server path.
    pub art: String,
    pub poster: String,
    /// What a recording rule is made for (a show's or film's guid); empty when unknown.
    pub record_guid: String,
    /// The airing's own guid (an episode's); a film's equals `record_guid`.
    pub episode_guid: String,
}

/// Amber: what one line of the Recordings view is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecKind {
    /// A recording the server has lined up.
    #[default]
    Scheduled,
    Series,
    Episode,
    Film,
}

/// Amber: one line of the Recordings view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveRec {
    /// The rule's id (empty for a scheduled recording).
    pub id: String,
    pub kind: RecKind,
    pub title: String,
    pub detail: String,
    /// Unix seconds a scheduled recording begins; 0 for a rule.
    pub begins: i64,
    /// What the rule is made for, and the show it belongs to (a film's and a series' own guid).
    pub guid: String,
    pub show: String,
    /// The rule a scheduled recording comes from.
    pub rule: String,
    /// Its poster, and a scheduled recording's channel.
    pub thumb: String,
    pub channel: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveRow {
    pub id: String,
    pub number: String,
    pub title: String,
    /// The channel's logo, a server path (may be empty).
    pub logo: String,
    pub slots: Vec<LiveSlot>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveStatus {
    #[default]
    Loading,
    Ready,
    /// The server has no DVR.
    None,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveTvModel {
    pub status: LiveStatus,
    pub rows: Vec<LiveRow>,
    /// A tune in flight: the channel's id.
    pub tuning: Option<String>,
    /// The last tune failed.
    pub tune_failed: bool,
    /// The server the art paths belong to (raw id).
    pub sid: u16,
    /// Amber: the guids a recording rule exists for.
    pub rules: Vec<String>,
    /// Amber: a short, passing status ("Recording Plebs", why a record failed); empty when none.
    pub note: String,
    /// Amber: the Recordings view's lines - the rules, then what is scheduled.
    pub recs: Vec<LiveRec>,
    /// Amber: a live channel is playing now: the guide shows it in a box, top right.
    pub video: bool,
    /// Amber: the guide channel that is playing (its row id) while the box shows it. The page opens with
    /// that channel selected, so the viewer navigates on from what they are watching.
    pub playing: Option<String>,
    /// Amber: what the server offers for the programme the recording page is open for; `None` until it answers.
    pub form: Option<RecordForm>,
}

/// What the guide asks of the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveTvOut {
    Tune { channel: String },
    /// Amber: end a recording rule. WRITES to the server.
    CancelRule { id: String },
    /// Amber: the focused programme has no guid to make a rule for: say that it cannot be recorded.
    NoRecord,
    /// Amber: the recording page opened for a programme: read what the server offers for it (reads only).
    OpenRecord { show: String, episode: String },
    /// Amber: record as set up on the recording page; `settings` are the ones changed. WRITES to the server.
    SetRecord { kind: RecKind, show: String, episode: String, title: String, settings: Vec<(String, String)> },
    /// Amber: change one setting of a rule. WRITES to the server.
    EditRule { id: String, setting: String, value: String },
    /// Amber: move a channel one place up (`-1`) or down (`1`) in the viewer's own order.
    MoveChannel { id: String, dir: i32 },
    /// Amber: leave the guide for Home (BACK with the sidebar holding focus), Home then the selected page.
    BackToHome,
}

const ELEM: u32 = 1;
/// Amber: the pointer's stops. The page is one focus element ([`ELEM`]); these are what a click
/// picks, never what focus lands on.
const E_VIDEO: u32 = 2;
const E_TAB_GUIDE: u32 = 3;
const E_TAB_RECS: u32 = 4;
const E_CELL: u32 = 0x10_0000;
const E_REC: u32 = 0x20_0000;
/// In an [`E_REC`] stop: a line of the right-hand list (the rules).
const E_REC_RULE: u32 = 0x8000;
/// The recording page's stops, with its own code below.
const E_RECORD: u32 = 0x30_0000;
/// The recording mark.
const REC_RED: [f32; 4] = [0.93, 0.27, 0.27, 1.0];
/// Group 0: the group a page's fresh entry seats focus in, so opening the guide lands in it.
const GROUP: GroupId = GroupId(0);

const LEFT: f32 = plx_ui::consts::MARGIN_X;
const RIGHT: f32 = plx_ui::consts::SCR_W - plx_ui::consts::MARGIN_X - plx_ui::widgets::PAGE_SHIFT_CLOSED;
/// Amber: the tab row (Guide | Recordings) stands where a library page's header row does; the
/// page's own content starts this far lower than it did without it.
const HEAD_SHIFT: f32 = 128.0;
const RULER_Y: f32 = 388.0 + HEAD_SHIFT;
const RULER_H: f32 = 34.0;
const GRID_Y: f32 = RULER_Y + RULER_H + 10.0;
const ROW_H: f32 = 84.0;
const ROW_GAP: f32 = 8.0;
const CHANNEL_W: f32 = 260.0;
const CELL_GAP: f32 = 6.0;
const X0: f32 = LEFT + CHANNEL_W + CELL_GAP;
/// The Recordings view: what is coming up at the left, the rules at the right.
const RECS_HEAD: f32 = 270.0;
const RECS_Y: f32 = 312.0;
const RECS_W: f32 = 980.0;
const RULES_X: f32 = LEFT + RECS_W + 72.0;
const REC_H: f32 = 92.0;
/// How far a right-hand column moves down to clear a playing channel's box.
const UNDER_BOX: f32 = 130.0;
const REC_PITCH: f32 = 104.0;
const DAY_H: f32 = 44.0;
/// The guide shows two hours across.
const WINDOW_S: i64 = 2 * 3600;
const HALF_HOUR: i64 = 1800;

/// Amber: the remote's colour keys as this TV reports them (red 486, green 487, yellow 488, blue 489; ).
/// How long an airing has left, in the app's one time-left wording ("47m left", "1h 47m left"), rounded up to the minute.
fn time_left_label(ends: i64, now: i64) -> String {
    plx_ui::fmt::time_left((ends - now).max(0) * 1000)
}

fn is_colour_key(wcode: u32) -> bool {
    matches!(wcode, 486..=489)
}

fn rows_visible() -> usize {
    (((plx_ui::consts::SCR_H - plx_ui::consts::MARGIN_Y - GRID_Y) / (ROW_H + ROW_GAP)).floor() as usize).max(1)
}

fn kind_word(kind: RecKind) -> &'static str {
    match kind {
        RecKind::Series => "Series",
        RecKind::Episode => "Episode",
        RecKind::Film => "Film",
        RecKind::Scheduled => "",
    }
}

pub struct LiveTvScreen {
    entry: EntryId,
    instance: InstanceId,
    /// Amber: focus is on the video box (OK takes the channel full screen).
    on_video: bool,
    model: LiveTvModel,
    /// Unix seconds, from the application's clock.
    now: i64,
    row: usize,
    slot: usize,
    first_row: usize,
    window: i64,
    /// Amber: the Recordings view is showing; focus is in its rules; each list's selected line and first visible one.
    recs: bool,
    in_rules: bool,
    rec_sel: usize,
    rec_first: usize,
    rule_sel: usize,
    rule_first: usize,
    /// Amber: the recording page, while it is open.
    record: Option<RecordView>,
    /// Focus is on the tab row.
    tabs: bool,
    /// The programme the guide was asked to open on ([`LiveTvScreen::open_at`]): its channel and when it begins.
    at: Option<(String, i64)>,
    /// Amber: the focused channel has been picked up (a colour key) and Up/Down carry it.
    moving: bool,
    hcaps: TabStrip,
    hpop: CtlPop<1>,
}

impl LiveTvScreen {
    pub const WORD: &'static str = "livetv";
    pub const SHAPE: &'static str = "LiveTvScreen{entry:u32,row:u32,slot:u32,recs:u32,sel:u32,tabs:u32,rules:u32,rule:u32,record:u32,at:u32}";

    pub fn new(entry: EntryId, instance: InstanceId) -> Self {
        Self { entry, instance, on_video: false, model: LiveTvModel::default(), now: 0, row: 0, slot: 0, first_row: 0, window: 0, recs: false, in_rules: false, rec_sel: 0, rec_first: 0, rule_sel: 0, rule_first: 0, record: None, at: None, tabs: false, moving: false, hcaps: TabStrip::new(), hpop: CtlPop::new() }
    }

    /// Amber: where a playing live channel's video is placed while the guide is up (1920x1080 screen space): top right,
    /// under the clock. The page leaves it clear.
    pub fn video_box() -> Rect {
        // pinned to the top right, under the clock
        let (w, h) = (416.0, 234.0);
        Rect::new(RIGHT - w + plx_ui::widgets::PAGE_SHIFT_CLOSED, 136.0, w, h)
    }

    /// Open on the programme that begins at `begins` on `channel` (a result of Search), not on what is on now.
    pub fn open_at(&mut self, channel: String, begins: i64) {
        self.at = Some((channel, begins));
        self.record = None;
        self.recs = false;
    }

    /// Is BACK about to leave the page, not put down a channel being moved or step back in the recording page?
    pub fn at_rest(&self) -> bool { !self.moving && self.record.is_none() }

    /// The Recordings view's two lists: what is lined up, and the rules.
    fn lined_up(&self) -> impl Iterator<Item = &LiveRec> { self.model.recs.iter().filter(|r| r.kind == RecKind::Scheduled) }
    fn rules(&self) -> impl Iterator<Item = &LiveRec> { self.model.recs.iter().filter(|r| r.kind != RecKind::Scheduled) }

    /// Is focus on the rules? Never on a list with nothing in it while the other has something.
    fn on_rules(&self) -> bool {
        (self.in_rules || self.lined_up().next().is_none()) && self.rules().next().is_some()
    }

    fn open_record<H: ContentLike>(&mut self, subject: RecordSubject, fx: &mut Effects<'_, H>) {
        let view = RecordView::new(subject);
        fx.push(Fx::App(AppFx::LiveTv(view.opening())));
        self.record = Some(view);
        fx.invalidate(Provenance::Input);
    }

    /// The recording page for the focused programme; one the guide has no guid for is refused by the application's note.
    fn record_focused<H: ContentLike>(&mut self, fx: &mut Effects<'_, H>) {
        let Some((row, s)) = self.focused() else { return };
        if s.record_guid.is_empty() {
            fx.push(Fx::App(AppFx::LiveTv(LiveTvOut::NoRecord)));
            return;
        }
        let subject = RecordSubject {
            show: s.record_guid.clone(), episode: s.episode_guid.clone(), title: s.title.clone(), subtitle: s.subtitle.clone(),
            meta: s.meta.clone(), summary: s.summary.clone(), channel: format!("{} {}", row.number, row.title).trim().to_owned(),
            begins: s.begins, ends: s.ends, art: s.art.clone(), poster: s.poster.clone(),
        };
        self.open_record(subject, fx);
    }

    /// The rule the Recordings view's focus is on: itself, or the one its scheduled recording comes from.
    fn focused_rule(&self) -> Option<LiveRec> {
        if self.on_rules() { return self.rules().nth(self.rule_sel).cloned(); }
        let of = self.lined_up().nth(self.rec_sel)?.rule.clone();
        self.rules().find(|r| r.id == of).cloned()
    }

    fn open_rule<H: ContentLike>(&mut self, fx: &mut Effects<'_, H>) {
        let Some(r) = self.focused_rule() else { return };
        // the guide knows more of it than the rule does, when it is on in the hours shown
        let known = self.model.rows.iter().flat_map(|row| &row.slots).find(|s| s.episode_guid == r.guid || s.record_guid == r.guid);
        let summary = known.filter(|_| r.kind != RecKind::Series).map(|s| s.summary.clone()).unwrap_or_default();
        let subject = RecordSubject {
            show: r.show.clone(), episode: if r.kind == RecKind::Series { String::new() } else { r.guid.clone() },
            title: r.title.clone(), subtitle: r.detail.clone(), summary, poster: r.thumb.clone(), ..Default::default()
        };
        self.open_record(subject, fx);
    }

    /// A key or click for the recording page.
    fn record_input<H: ContentLike>(&mut self, fx: &mut Effects<'_, H>, act: impl FnOnce(&mut RecordView, &LiveTvModel, &mut Vec<LiveTvOut>) -> Outcome) -> Handled {
        let Some(view) = self.record.as_mut() else { return Handled::No };
        let mut out = Vec::new();
        let outcome = act(view, &self.model, &mut out);
        for o in out { fx.push(Fx::App(AppFx::LiveTv(o))); }
        if outcome == Outcome::Close { self.record = None; }
        if outcome == Outcome::Pass { return Handled::No; }
        fx.invalidate(Provenance::Input);
        Handled::Yes
    }

    /// Amber: a page that has had no snapshot yet; the feed rebuilds one for it whatever its stamp.
    pub fn wants_model(&self) -> bool {
        self.now == 0
    }

    /// The application's snapshot and clock. `true` when what the page shows changed.
    pub fn input(&mut self, model: LiveTvModel, now: i64) -> bool {
        let minute_moved = now / 60 != self.now / 60;
        self.now = now;
        // what focus is on, by identity: a refresh may add or drop airings before it
        let held = self.focused().map(|(row, s)| (row.id.clone(), s.begins));
        let changed = model != self.model;
        if changed {
            let first = self.model.rows.is_empty() && !model.rows.is_empty();
            self.model = model;
            if first {
                // open on the channel that is playing, so the viewer goes on from it; the row is chosen here, with the
                // rows, so the first frame already shows it and the guide never lands on the first channel and jumps
                self.row = self.model.playing.as_deref()
                    .and_then(|id| self.model.rows.iter().position(|r| r.id == id))
                    .unwrap_or(0);
                self.window = (now / HALF_HOUR) * HALF_HOUR;
                self.slot = self.slot_at(self.row, now);
                self.follow();
            } else if let Some((id, begins)) = held {
                if let Some(r) = self.model.rows.iter().position(|r| r.id == id) {
                    self.row = r;
                    self.slot = self.model.rows[r].slots.iter().position(|s| s.begins == begins)
                        .unwrap_or_else(|| self.slot_at(r, begins));
                }
            }
            if let Some((row, begins)) = self.at.take().and_then(|(id, begins)| Some((self.model.rows.iter().position(|r| r.id == id)?, begins))) {
                self.row = row;
                self.slot = self.slot_at(row, begins);
                self.follow();
            }
            self.rec_sel = self.rec_sel.min(self.lined_up().count().saturating_sub(1));
            self.rule_sel = self.rule_sel.min(self.rules().count().saturating_sub(1));
            self.rec_first = self.rec_first.min(self.rec_sel);
            self.rule_first = self.rule_first.min(self.rule_sel);
            if let Some(view) = self.record.as_mut() { view.settle(&self.model); }
            self.row = self.row.min(self.model.rows.len().saturating_sub(1));
            let n = self.model.rows.get(self.row).map_or(0, |r| r.slots.len());
            self.slot = self.slot.min(n.saturating_sub(1));
        }
        if self.moving { self.follow(); }
        // a programme that finishes while focused hands focus on to what follows it
        let live = self.first_live(self.row);
        let moved_on = self.slot < live;
        if moved_on {
            self.slot = live;
            self.follow();
        }
        // the guide keeps up with the clock: the two hours shown never start before the half hour in
        // progress. Time passes with no key to `follow` it: the page left open, or covered by the player
        // for hours, after which the listings no longer reach back to where the window stood
        self.window = self.window.max(self.floor_now());
        changed || minute_moved || moved_on
    }

    fn focused(&self) -> Option<(&LiveRow, &LiveSlot)> {
        let row = self.model.rows.get(self.row)?;
        Some((row, row.slots.get(self.slot)?))
    }

    /// The programme of row `r` on at `t`, else the first after it, else the last.
    fn slot_at(&self, r: usize, t: i64) -> usize {
        let Some(row) = self.model.rows.get(r) else { return 0 };
        row.slots.iter().position(|s| s.begins <= t && t < s.ends)
            .or_else(|| row.slots.iter().position(|s| s.begins >= t))
            .unwrap_or(row.slots.len().saturating_sub(1))
            .max(self.first_live(r))
    }

    /// The first airing of row `r` that has not finished: nothing before it can take focus
    /// (the guide shows what has aired, dimmed, but offers only what is on now or later).
    fn first_live(&self, r: usize) -> usize {
        let Some(row) = self.model.rows.get(r) else { return 0 };
        row.slots.iter().position(|s| s.ends > self.now).unwrap_or(row.slots.len().saturating_sub(1))
    }

    fn floor_now(&self) -> i64 {
        (self.now / HALF_HOUR) * HALF_HOUR
    }

    /// Keep the focused programme inside the two hours shown.
    fn follow(&mut self) {
        let Some((_, s)) = self.focused() else { return };
        let (begins, ends) = (s.begins, s.ends);
        let start = begins.max(self.floor_now());
        if start < self.window {
            self.window = (start / HALF_HOUR) * HALF_HOUR;
        } else if start >= self.window + WINDOW_S - HALF_HOUR {
            self.window = (start / HALF_HOUR) * HALF_HOUR - HALF_HOUR;
        }
        self.window = self.window.max(self.floor_now());
        let _ = ends;
        let visible = rows_visible();
        if self.row < self.first_row {
            self.first_row = self.row;
        } else if self.row >= self.first_row + visible {
            self.first_row = self.row + 1 - visible;
        }
    }

    /// Amber: keys on the tab row. Left and Right move between the tabs and show each as they land
    /// (two tabs: a view each); Down goes back into the page.
    fn tab_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        match key {
            Key::Left if self.recs => self.recs = false,
            Key::Left => return Handled::No,
            Key::Right if !self.recs => {
                self.show_recs();
            }
            Key::Right if self.recs && self.model.video => { self.tabs = false; self.on_video = true; }
            Key::Right | Key::Up | Key::Ok => return Handled::Yes,
            // an empty Recordings view has nothing to go down to
            Key::Down if self.recs && self.model.recs.is_empty() => return Handled::Yes,
            Key::Down => self.tabs = false,
            _ => return Handled::No,
        }
        fx.invalidate(Provenance::Input);
        Handled::Yes
    }

    fn show_recs(&mut self) {
        self.recs = true;
        self.in_rules = false;
        (self.rec_sel, self.rec_first, self.rule_sel, self.rule_first) = (0, 0, 0, 0);
    }

    /// The tab row, laid out the way the library pages' header row is.
    fn header(&self, measure: &dyn plx_machine::machine::Measure) -> (PageHeader, plx_ui::page_header::HeaderLayout) {
        let tab = |label: &str, on: bool| HeaderItem { label: label.to_owned(), selected_plate: on, focusable: true, ..Default::default() };
        let spec = PageHeaderSpec { left: vec![tab("Guide", !self.recs), tab("Recordings", self.recs)], ..Default::default() };
        let page = PageHeader::new(spec, &[], measure);
        let layout = page.layout(plx_ui::consts::SCR_W, measure);
        (page, layout)
    }

    /// Amber: keys in the Recordings view: two lists side by side. Up from a list's first line goes to the tabs, OK opens
    /// the recording page of the line's rule.
    fn rec_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        let rules = self.on_rules();
        let n = if rules { self.rules().count() } else { self.lined_up().count() };
        let sel = if rules { &mut self.rule_sel } else { &mut self.rec_sel };
        match key {
            Key::Up if *sel > 0 => *sel -= 1,
            Key::Up => self.tabs = true,
            Key::Down if *sel + 1 < n => *sel += 1,
            Key::Right if !rules && self.rules().next().is_some() => self.in_rules = true,
            Key::Left if rules && self.lined_up().next().is_some() => self.in_rules = false,
            Key::Ok => self.open_rule(fx),
            Key::Down | Key::Right => return Handled::Yes,
            _ => return Handled::No,
        }
        self.follow_recs();
        fx.invalidate(Provenance::Input);
        Handled::Yes
    }

    /// Where each visible line of the "Coming up" list stands from `first`, and the day it opens (empty when the line
    /// before it is on the same day).
    fn rec_lines(&self, first: usize) -> Vec<(usize, f32, String)> {
        let (mut y, mut last, mut out) = (RECS_Y, String::new(), Vec::new());
        for (i, r) in self.lined_up().enumerate().skip(first) {
            let day = record::day(r.begins, self.now);
            let new = day != last;
            if new {
                if !out.is_empty() { y += 8.0; }
                y += DAY_H;
            }
            if y + REC_H > plx_ui::consts::SCR_H - plx_ui::consts::MARGIN_Y { break; }
            out.push((i, y, if new { day.clone() } else { String::new() }));
            y += REC_PITCH;
            last = day;
        }
        out
    }

    /// The `i`th visible rule.
    fn rule_rect(&self, i: usize) -> Rect {
        let y = RECS_Y + DAY_H + if self.model.video { UNDER_BOX } else { 0.0 };
        Rect::new(RULES_X, y + i as f32 * REC_PITCH, RIGHT - RULES_X, REC_H)
    }

    fn rules_visible(&self) -> usize {
        ((plx_ui::consts::SCR_H - plx_ui::consts::MARGIN_Y - self.rule_rect(0).y + (REC_PITCH - REC_H)) / REC_PITCH) as usize
    }

    fn follow_recs(&mut self) {
        self.rec_first = self.rec_first.min(self.rec_sel);
        while self.rec_first < self.rec_sel && self.rec_lines(self.rec_first).last().is_some_and(|l| l.0 < self.rec_sel) { self.rec_first += 1; }
        self.rule_first = self.rule_first.min(self.rule_sel).max((self.rule_sel + 1).saturating_sub(self.rules_visible()));
    }

    /// Amber: keys while a channel is being moved. Up/Down carry it (the application keeps the order and
    /// the page follows it by identity), OK puts it down.
    fn move_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        match key {
            Key::Up | Key::Down => {
                let dir = if key == Key::Up { -1 } else { 1 };
                let to = self.row as i32 + dir;
                if to >= 0 && (to as usize) < self.model.rows.len() {
                    if let Some(row) = self.model.rows.get(self.row) {
                        fx.push(Fx::App(AppFx::LiveTv(LiveTvOut::MoveChannel { id: row.id.clone(), dir })));
                    }
                }
            }
            Key::Ok => self.moving = false,
            _ => {}
        }
        fx.invalidate(Provenance::Input);
        Handled::Yes
    }

    fn key_press<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        if self.record.is_some() { return self.record_input(fx, |view, model, out| view.key(key, model, out)); }
        if self.moving { return self.move_key(key, fx); }
        if self.on_video {
            match key {
                Key::Ok => fx.push(Fx::App(AppFx::LiveTv(LiveTvOut::Tune { channel: String::new() }))),
                Key::Left => { self.on_video = false; self.tabs = true; }
                Key::Down => self.on_video = false,
                Key::Up | Key::Right => return Handled::Yes,
                _ => return Handled::No,
            }
            fx.invalidate(Provenance::Input);
            return Handled::Yes;
        }
        if self.tabs { return self.tab_key(key, fx); }
        if self.recs { return self.rec_key(key, fx); }
        // Up from the top channel goes to the tab row
        if key == Key::Up && self.row == 0 && self.model.status == LiveStatus::Ready {
            // the playing channel's box is the first stop at the top; the tab row is Left of it
            if self.model.video { self.on_video = true; } else { self.tabs = true; }
            fx.invalidate(Provenance::Input);
            return Handled::Yes;
        }
        if self.model.rows.is_empty() {
            return Handled::No;
        }
        let anchor = self.focused().map_or(self.now, |(_, s)| s.begins.max(self.window).max(self.now));
        match key {
            Key::Up if self.row > 0 => {
                self.row -= 1;
                self.slot = self.slot_at(self.row, anchor);
            }
            Key::Down if self.row + 1 < self.model.rows.len() => {
                self.row += 1;
                self.slot = self.slot_at(self.row, anchor);
            }
            Key::Up | Key::Down => return Handled::Yes,
            Key::Right => {
                let n = self.model.rows[self.row].slots.len();
                if self.slot + 1 < n { self.slot += 1; } else { return Handled::Yes; }
            }
            Key::Left => {
                // the earliest programme still on the guide: Left goes on to the sidebar
                let earliest = self.slot <= self.first_live(self.row);
                if earliest { return Handled::No; }
                self.slot -= 1;
            }
            Key::Ok => {
                if let Some((row, s)) = self.focused() {
                    if s.begins <= self.now && self.now < s.ends && self.model.tuning.is_none() {
                        fx.push(Fx::App(AppFx::LiveTv(LiveTvOut::Tune { channel: row.id.clone() })));
                    } else if s.begins > self.now {
                        // on later: there is nothing to play yet, so OK sets up its recording
                        self.record_focused(fx);
                    }
                }
                return Handled::Yes;
            }
            _ => return Handled::No,
        }
        self.follow();
        fx.invalidate(Provenance::Input);
        Handled::Yes
    }

    fn x_of(&self, t: i64) -> f32 {
        let per_s = (RIGHT - X0) / WINDOW_S as f32;
        X0 + (t - self.window) as f32 * per_s
    }

    fn row_y(&self, r: usize) -> f32 {
        GRID_Y + (r as f32 - self.first_row as f32) * (ROW_H + ROW_GAP)
    }

    fn focus_rect(&self) -> Rect {
        if let Some(view) = &self.record { return view.focus_rect(); }
        if self.recs {
            if self.on_rules() {
                return self.rule_rect(self.rule_sel - self.rule_first.min(self.rule_sel));
            }
            let y = self.rec_lines(self.rec_first).iter().find(|l| l.0 == self.rec_sel).map_or(RECS_Y, |l| l.1);
            return Rect::new(LEFT, y, RECS_W, REC_H);
        }
        let Some((_, s)) = self.focused() else { return Rect::new(X0, GRID_Y, 10.0, ROW_H) };
        let x = self.x_of(s.begins).max(X0);
        let r = self.x_of(s.ends).min(RIGHT);
        Rect::new(x, self.row_y(self.row), (r - x - CELL_GAP).max(10.0), ROW_H)
    }

    fn text(p: Painter, s: &str, x: f32, cy: f32, sz: i32, ink: [f32; 4], bold: i32, max_w: f32) {
        let shown = plx_gfx::text::elide(s, max_w.max(10.0), sz, bold, false);
        let Ok(c) = CString::new(shown) else { return };
        let y = plx_gfx::text::text_vcenter_y(sz, bold, cy);
        p.text(c.as_ptr(), x, y, sz, ink, 0, bold);
    }

    /// `s` over at most two lines `max_w` wide, broken between words; the second line is elided
    /// when the rest does not fit. A name that fits on one line leaves the second empty.
    fn two_lines(s: &str, sz: i32, max_w: f32) -> [String; 2] {
        let fits = |t: &str| CString::new(t).is_ok_and(|c| plx_gfx::text::text_width(c.as_ptr(), sz, 0) <= max_w);
        if fits(s) {
            return [s.to_owned(), String::new()];
        }
        let words: Vec<&str> = s.split_whitespace().collect();
        let mut n = 1;
        while n < words.len() && fits(&words[..=n].join(" ")) {
            n += 1;
        }
        [words[..n.min(words.len())].join(" "), words[n.min(words.len())..].join(" ")]
    }

    fn clock(&self, t: i64) -> String {
        let hm = plx_platform::i18n::local_clock_time(t).unwrap_or([0, 0]);
        // CLDR puts a NARROW no-break space before AM/PM, which the UI faces do not carry
        plx_platform::i18n::current().time_of_day(hm).unwrap_or_default().replace('\u{202f}', " ")
    }

    /// The details panel's artwork card: right of the text, under the clock.
    fn art_rect() -> Rect {
        let (w, h) = (416.0, 234.0);
        Rect::new(RIGHT - w, RULER_Y - 20.0 - h, w, h)
    }

    fn draw_art(&self, p: Painter) {
        let Some((_, s)) = self.focused() else { return };
        let path = if !s.art.is_empty() { &s.art } else { &s.poster };
        if path.is_empty() { return; }
        let (tex, iw, ih) = plx_ui::widgets::resolve_tex_wh_on(self.model.sid, path, 960, 960, 0);
        let slot = Self::art_rect();
        // the card takes the picture's shape: a guide's art is often a poster, and cropping a poster
        // to a landscape card cut it to its middle third. Right-aligned, the slot's height.
        let shape = if tex != 0 && iw > 0.0 && ih > 0.0 { (iw / ih).clamp(0.5, 16.0 / 9.0) } else { 2.0 / 3.0 };
        let w = slot.h * shape;
        let r = Rect::new(slot.x + slot.w - w, slot.y, w, slot.h);
        p.rrect(r, 16.0, 16.0, theme::SURFACE_PANEL());
        if tex == 0 || iw <= 0.0 || ih <= 0.0 { return; }
        // cover the card: crop the image to the card's shape
        let (ra, ia) = (r.w / r.h, iw / ih);
        let uv = if ia > ra {
            let u = (1.0 - ra / ia) * 0.5;
            [u, 0.0, 1.0 - u, 1.0]
        } else {
            let v = (1.0 - ia / ra) * 0.5;
            [0.0, v, 1.0, 1.0 - v]
        };
        p.tex_uv(tex, uv, r, 16.0, [1.0, 1.0, 1.0, 1.0]);
    }

    fn draw_details(&self, p: Painter, measure: &dyn plx_machine::machine::Measure) {
        let Some((row, s)) = self.focused() else { return };
        // the text stops short of the artwork card
        let w = (Self::art_rect().x - 48.0 - LEFT).min(1080.0);
        Self::text(p, &s.title, LEFT, 104.0 + HEAD_SHIFT, theme::size::TITLE, theme::TEXT_PRIMARY(), 1, w);
        let mut y = 152.0 + HEAD_SHIFT;
        if !s.subtitle.is_empty() {
            Self::text(p, &s.subtitle, LEFT, y, theme::size::BODY, theme::TEXT_PRIMARY(), 1, w);
            y += 40.0;
        }
        let mut meta = s.meta.clone();
        let channel = format!("{} {}", row.number, row.title);
        let timing = if s.begins <= self.now && self.now < s.ends {
            time_left_label(s.ends, self.now)
        } else {
            format!("{} - {}", self.clock(s.begins), self.clock(s.ends))
        };
        for part in [timing, channel] {
            if !meta.is_empty() { meta.push_str("  \u{b7}  "); }
            meta.push_str(&part);
        }
        Self::text(p, &meta, LEFT, y, theme::size::CAPTION, theme::TEXT_SECONDARY(), 0, w);
        y += 42.0;
        // the synopsis, wrapped to three lines
        let mut line = String::new();
        let mut lines = 0;
        let width = |t: &str| CString::new(t).map_or(0.0, |c| measure.width(&c, theme::size::LABEL, false));
        for word in s.summary.split_whitespace() {
            let trial = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if width(&trial) > w && !line.is_empty() {
                lines += 1;
                let last = lines == 3;
                Self::text(p, &if last { format!("{line} {word}") } else { line.clone() }, LEFT, y, theme::size::LABEL, theme::TEXT_READING(), 0, w);
                y += 34.0;
                line = word.to_owned();
                if last { line.clear(); break; }
            } else {
                line = trial;
            }
        }
        if !line.is_empty() && lines < 3 {
            Self::text(p, &line, LEFT, y, theme::size::LABEL, theme::TEXT_READING(), 0, w);
        }
        // Amber: recording - its state, a passing note, and the key that changes it
        if !s.record_guid.is_empty() {
            let series = self.model.rules.iter().any(|g| *g == s.record_guid);
            let single = s.episode_guid != s.record_guid && self.model.rules.iter().any(|g| *g == s.episode_guid);
            let recording = series || single;
            let film = s.episode_guid.is_empty() || s.episode_guid == s.record_guid;
            let hint = if !self.model.note.is_empty() {
                self.model.note.clone()
            } else {
                // OK plays what is on now, so there it has to be held
                let key = if s.begins > self.now { "OK or REC" } else { "REC or hold OK" };
                if series { format!("Recording the series \u{b7} {key} to change it") }
                else if single && !film { format!("Recording this episode \u{b7} {key} to change it") }
                else if recording { format!("Recording this film \u{b7} {key} to change it") }
                else { format!("{key} to set up a recording") }
            };
            let ink = if recording { theme::TEXT_PRIMARY() } else { theme::TEXT_SECONDARY() };
            let cy = 352.0 + HEAD_SHIFT;
            if recording { p.rrect(Rect::new(LEFT, cy - 8.0, 16.0, 16.0), 8.0, 8.0, REC_RED); }
            let x = if recording { LEFT + 28.0 } else { LEFT };
            Self::text(p, &hint, x, cy, theme::size::CAPTION, ink, if recording { 1 } else { 0 }, w - (x - LEFT));
        }
    }

    /// Amber: the Recordings view - what the server has lined up, day by day, and the rules it comes from.
    fn draw_recs(&self, p: Painter, active: bool, measure: &dyn plx_machine::machine::Measure) {
        if !self.model.note.is_empty() {
            Self::text(p, &self.model.note, LEFT + 420.0, 48.0 + HEAD_SHIFT, theme::size::CAPTION, theme::TEXT_SECONDARY(), 0, 780.0);
        }
        if self.model.recs.is_empty() {
            Self::text(p, "Nothing is set to record yet.", LEFT, 480.0, theme::size::TITLE, theme::TEXT_PRIMARY(), 1, 1200.0);
            Self::text(p, "Pick a programme that is on later in the guide and press OK.", LEFT, 540.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 1200.0);
            return;
        }
        let on_rules = self.on_rules();
        Self::text(p, "Coming up", LEFT, RECS_HEAD, theme::size::BODY, theme::TEXT_PRIMARY(), 1, RECS_W);
        let lined: Vec<&LiveRec> = self.lined_up().collect();
        if lined.is_empty() {
            Self::text(p, "Nothing in the guide yet for what you record.", LEFT, RECS_Y + DAY_H + REC_H * 0.5, theme::size::LABEL, theme::TEXT_SECONDARY(), 0, RECS_W);
        }
        for (i, y, day) in self.rec_lines(self.rec_first) {
            if !day.is_empty() { Self::text(p, &day, LEFT, y - 24.0, theme::size::CAPTION, theme::TEXT_SECONDARY(), 1, RECS_W); }
            let r = lined[i];
            let kind = self.rules().find(|x| x.id == r.rule).map_or("", |x| kind_word(x.kind));
            let title = record::joined(&r.title, &r.detail);
            record::airing(p, Rect::new(LEFT, y, RECS_W, REC_H), self.model.sid, &r.thumb, &title,
                &record::joined(&if r.begins <= self.now { "Recording now".to_owned() } else { record::clock(r.begins) }, &r.channel), if kind.is_empty() { "Will record" } else { kind },
                active && !on_rules && i == self.rec_sel, measure);
        }
        Self::text(p, "What you record", RULES_X, RECS_HEAD + if self.model.video { UNDER_BOX } else { 0.0 }, theme::size::BODY, theme::TEXT_PRIMARY(), 1, 600.0);
        for (k, r) in self.rules().enumerate().skip(self.rule_first).take(self.rules_visible()) {
            let coming = lined.iter().filter(|x| x.rule == r.id).count();
            let line = match (r.kind, coming) {
                (RecKind::Series, 0) => "Series \u{b7} nothing in the guide yet".to_owned(),
                (RecKind::Series, n) => format!("Series \u{b7} {n} coming up"),
                (kind, _) => record::joined(kind_word(kind), &r.detail),
            };
            record::airing(p, self.rule_rect(k - self.rule_first), self.model.sid, &r.thumb, &r.title, &line, "",
                active && on_rules && k == self.rule_sel, measure);
        }
    }

    fn draw_ruler(&self, p: Painter) {
        let band = theme::with_a(theme::TEXT_PRIMARY(), 0.06);
        p.rrect(Rect::new(LEFT, RULER_Y, CHANNEL_W, RULER_H), 4.0, 4.0, band);
        Self::text(p, "TODAY", LEFT + 16.0, RULER_Y + RULER_H * 0.5, theme::size::MICRO, theme::TEXT_SECONDARY(), 1, CHANNEL_W);
        let mut t = self.window;
        while t < self.window + WINDOW_S {
            let x = self.x_of(t);
            let w = self.x_of(t + HALF_HOUR) - x - CELL_GAP;
            p.rrect(Rect::new(x, RULER_Y, w.min(RIGHT - x), RULER_H), 4.0, 4.0, band);
            Self::text(p, &self.clock(t), x + 14.0, RULER_Y + RULER_H * 0.5, theme::size::MICRO, theme::TEXT_SECONDARY(), 0, w - 20.0);
            t += HALF_HOUR;
        }
        // where "now" is
        let xn = self.x_of(self.now);
        if xn > X0 && xn < RIGHT {
            p.rrect(Rect::new(xn - 1.0, RULER_Y, 2.0, plx_ui::consts::SCR_H - RULER_Y - plx_ui::consts::MARGIN_Y), 1.0, 1.0,
                theme::RAIL_CURRENT());
        }
    }

    /// `active`: focus is in the guide. Once Left has handed it to the sidebar the guide shows no
    /// focused plate, so the page never looks as if it still held focus.
    fn draw_grid(&self, p: Painter, active: bool) {
        let visible = rows_visible();
        let idle = theme::with_a(theme::TEXT_PRIMARY(), 0.08);
        let aired = theme::scrim(0.35);
        for r in self.first_row..(self.first_row + visible).min(self.model.rows.len()) {
            let row = &self.model.rows[r];
            let y = self.row_y(r);
            let carried = self.moving && r == self.row;
            p.rrect(Rect::new(LEFT, y, CHANNEL_W, ROW_H), 6.0, 6.0, if carried { theme::with_a(theme::RAIL_CURRENT(), 0.45) } else { theme::with_a(theme::TEXT_PRIMARY(), 0.05) });
            // the logo, fitted into a box on the left; the number (and the name, without a logo) beside it
            let logo = Rect::new(LEFT + 10.0, y + 12.0, 80.0, ROW_H - 24.0);
            let drew = !row.logo.is_empty() && {
                let (tex, iw, ih) = plx_ui::widgets::resolve_tex_wh_on(self.model.sid, &row.logo, 160, 120, 1);
                if tex != 0 && iw > 0.0 && ih > 0.0 {
                    let k = (logo.w / iw).min(logo.h / ih);
                    let (w, h) = (iw * k, ih * k);
                    p.tex(tex, Rect::new(logo.x + (logo.w - w) * 0.5, logo.y + (logo.h - h) * 0.5, w, h), 0.0, [1.0, 1.0, 1.0, 1.0]);
                    true
                } else { false }
            };
            let tx = if drew { logo.x + logo.w + 12.0 } else { LEFT + 14.0 };
            let tw = LEFT + CHANNEL_W - 10.0 - tx;
            // the number, then the name over up to two lines (it was cut after five letters)
            let [first, second] = Self::two_lines(&row.title, theme::size::MICRO, tw);
            let name_y = if second.is_empty() { y + 56.0 } else { y + 46.0 };
            Self::text(p, &row.number, tx, if second.is_empty() { y + 26.0 } else { y + 20.0 }, theme::size::CAPTION, theme::RAIL_CURRENT(), 1, tw);
            Self::text(p, &first, tx, name_y, theme::size::MICRO, theme::TEXT_SECONDARY(), 0, tw);
            if !second.is_empty() {
                Self::text(p, &second, tx, name_y + 22.0, theme::size::MICRO, theme::TEXT_SECONDARY(), 0, tw);
            }
            for (i, s) in row.slots.iter().enumerate() {
                if s.ends <= self.window || s.begins >= self.window + WINDOW_S { continue; }
                let x = self.x_of(s.begins).max(X0);
                let right = self.x_of(s.ends).min(RIGHT);
                let w = right - x - CELL_GAP;
                if w < 4.0 { continue; }
                let cell = Rect::new(x, y, w, ROW_H);
                let focused = active && r == self.row && i == self.slot;
                if focused {
                    p.rrect(cell, 6.0, 6.0, theme::ACCENT());
                } else {
                    p.rrect(cell, 6.0, 6.0, idle);
                    // what has already aired of it
                    let xn = self.x_of(self.now).min(right);
                    if xn > x {
                        p.rrect(Rect::new(x, y, (xn - x).min(w), ROW_H), 6.0, 6.0, aired);
                    }
                }
                let (ink, sub) = if focused { (theme::ACCENT_INK(), theme::ACCENT_INK()) } else { (theme::TEXT_PRIMARY(), theme::TEXT_SECONDARY()) };
                if w > 40.0 && !s.record_guid.is_empty() {
                    let series = self.model.rules.iter().any(|g| *g == s.record_guid);
                    let single = !series && !s.episode_guid.is_empty() && self.model.rules.iter().any(|g| *g == s.episode_guid);
                    if series && w > 80.0 {
                        // the series: three dots, each fainter than the last
                        for (i, a) in [1.0f32, 0.6, 0.3].iter().enumerate() {
                            let c = [REC_RED[0], REC_RED[1], REC_RED[2], REC_RED[3] * a];
                            p.rrect(Rect::new(x + w - 22.0 - 15.0 * i as f32, y + 10.0, 12.0, 12.0), 6.0, 6.0, c);
                        }
                    } else if series || single {
                        p.rrect(Rect::new(x + w - 22.0, y + 10.0, 12.0, 12.0), 6.0, 6.0, REC_RED);
                    }
                }
                let tw = w - 24.0;
                // a sliver too narrow to read carries no text at all; a narrow slot carries its
                // title alone, centred, rather than a title and a squashed time range
                let tuning_here = focused && (self.model.tuning.as_deref() == Some(row.id.as_str()) || self.model.tune_failed);
                if tw > 56.0 && tw < 150.0 && !tuning_here {
                    Self::text(p, &s.title, x + 14.0, y + ROW_H * 0.5, theme::size::CAPTION, ink, if focused { 1 } else { 0 }, tw);
                } else if tw > 56.0 {
                    Self::text(p, &s.title, x + 14.0, y + 28.0, theme::size::CAPTION, ink, if focused { 1 } else { 0 }, tw);
                    // the tune's state is told quietly, on the focused airing's own second line
                    let line = if focused && self.model.tuning.as_deref() == Some(row.id.as_str()) {
                        "Tuning\u{2026}".to_string()
                    } else if focused && self.model.tune_failed {
                        "Couldn't tune".to_string()
                    } else if focused && s.begins <= self.now && self.now < s.ends {
                        time_left_label(s.ends, self.now)
                    } else {
                        format!("{} - {}", self.clock(s.begins), self.clock(s.ends))
                    };
                    Self::text(p, &line, x + 14.0, y + 58.0, theme::size::MICRO, sub, 0, tw);
                }
            }
        }
    }

    /// Amber: the pointer's stops: the two tabs, the playing channel's box, and every visible
    /// programme (or recording line). A click picks one (`pick`); none of them takes focus by hover.
    fn record_stops<H: ContentLike>(&self, f: &mut DrawFrame<'_, '_, H>, p: Painter, video: bool) {
        use plx_ui::screen::{Activate, Hover, Stop};
        let add = |f: &mut DrawFrame<'_, '_, H>, elem: u32, rect: Rect| {
            f.stop(p, Stop { key: FocusKey { entry: self.entry, elem }, rect, rest_rect: rect, clip: Rect::FULL,
                hover: Hover::Ignore, activate: Activate::Direct });
        };
        if let Some(view) = &self.record {
            for (code, rect) in view.stops(&self.model) { add(f, E_RECORD | code, rect); }
            return;
        }
        let (_, layout) = self.header(f.measure);
        for (i, item) in layout.items.iter().take(2).enumerate() {
            add(f, if i == 0 { E_TAB_GUIDE } else { E_TAB_RECS }, item.plate);
        }
        if video {
            let mut b = Self::video_box();
            b.x -= plx_ui::widgets::PAGE_SHIFT_CLOSED;
            add(f, E_VIDEO, b);
        }
        let visible = rows_visible();
        if self.recs {
            for (k, y, _) in self.rec_lines(self.rec_first) { add(f, E_REC | k as u32, Rect::new(LEFT, y, RECS_W, REC_H)); }
            for k in self.rule_first..(self.rule_first + self.rules_visible()).min(self.rules().count()) {
                add(f, E_REC | E_REC_RULE | k as u32, self.rule_rect(k - self.rule_first));
            }
            return;
        }
        for r in self.first_row..(self.first_row + visible).min(self.model.rows.len()) {
            for (i, s) in self.model.rows[r].slots.iter().enumerate() {
                if s.ends <= self.window || s.begins >= self.window + WINDOW_S || i < self.first_live(r) { continue; }
                let x = self.x_of(s.begins).max(X0);
                let w = self.x_of(s.ends).min(RIGHT) - x - CELL_GAP;
                if w < 4.0 { continue; }
                add(f, E_CELL | ((r as u32) << 10) | i as u32, Rect::new(x, self.row_y(r), w, ROW_H));
            }
        }
    }

    /// Amber: a click on one of [`Self::record_stops`]'s stops. A programme is selected, and
    /// tuned as OK would when it is on now; a tab shows its view; the box takes the channel full
    /// screen. Focus comes to the page as the click lands.
    fn pick<H: ContentLike>(&mut self, e: u32, holds: bool, fx: &mut Effects<'_, H>) -> Handled {
        if self.moving { return Handled::Yes; }
        let (instance, entry) = (self.instance, self.entry);
        let to_page = move |fx: &mut Effects<'_, H>| if !holds {
            fx.push(Fx::Deliver(MachineId::Instance(instance), Delivery::Screen(ScreenEvent::Enter(Enter::Fresh {
                focus: FocusTarget::Elem(FocusKey { entry, elem: ELEM }) }))));
        };
        if self.record.is_some() {
            if e & 0xfff0_0000 != E_RECORD { return Handled::No; }
            to_page(fx);
            return self.record_input(fx, |view, model, out| view.pick(e & 0xffff, model, out));
        }
        let ok = match e {
            E_TAB_GUIDE | E_TAB_RECS => {
                let recs = e == E_TAB_RECS;
                if recs && !self.recs { self.show_recs(); }
                self.recs = recs;
                self.tabs = true;
                self.on_video = false;
                false
            }
            E_VIDEO if self.model.video => { self.tabs = false; self.on_video = true; true }
            e if e & 0xfff0_0000 == E_REC => {
                let (rule, k) = (e & E_REC_RULE != 0, (e & 0x7fff) as usize);
                if k >= if rule { self.rules().count() } else { self.lined_up().count() } { return Handled::Yes; }
                self.tabs = false; self.on_video = false; self.in_rules = rule;
                if rule { self.rule_sel = k; } else { self.rec_sel = k; }
                true
            }
            e if e & 0xfff0_0000 == E_CELL => {
                let (r, i) = (((e & 0xf_ffff) >> 10) as usize, (e & 0x3ff) as usize);
                if self.model.rows.get(r).is_none_or(|row| i >= row.slots.len()) { return Handled::Yes; }
                self.recs = false; self.tabs = false; self.on_video = false;
                self.row = r;
                self.slot = i;
                self.follow();
                true
            }
            _ => return Handled::No,
        };
        to_page(fx);
        fx.invalidate(Provenance::Input);
        if ok { self.key_press(Key::Ok, fx) } else { Handled::Yes }
    }

    fn draw_status(&self, p: Painter) {
        let text = match self.model.status {
            LiveStatus::Loading => "Loading the guide\u{2026}",
            LiveStatus::None => "There is no Live TV on this server.",
            LiveStatus::Failed => "The guide could not be loaded.",
            LiveStatus::Ready if self.model.rows.is_empty() => "No channels.",
            LiveStatus::Ready => return,
        };
        Self::text(p, text, LEFT, 540.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 1200.0);
    }
}

impl LogicalState for LiveTvScreen {
    fn write(&self, c: &mut Canon) {
        c.u32(self.entry.0).u32(self.row as u32).u32(self.slot as u32).u32(self.recs as u32).u32(self.rec_sel as u32).u32(self.tabs as u32);
        let (level, at) = self.record.as_ref().map_or((0, 0), RecordView::canon);
        c.u32(self.in_rules as u32).u32(self.rule_sel as u32).u32(level).u32(at);
    }
    fn probe(&self, out: &mut String) {
        out.push_str(&format!("livetv rows={} row={} slot={} record={:?}", self.model.rows.len(), self.row, self.slot, self.record.as_ref().map(RecordView::canon)));
    }
}

impl<H: ContentLike> Machine<H> for LiveTvScreen {
    type Ev = ScreenEvent<H>;

    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        // The guide answers keys only while it HOLDS focus: once Left has handed focus to the
        // sidebar, Up/Down/Right/OK are the sidebar's, never the grid's underneath it.
        let holds = cx.focus.current.is_some_and(|k| k.entry == self.entry && k.elem == ELEM);
        match ev {
            ScreenEvent::Enter(_) | ScreenEvent::Uncover | ScreenEvent::StoreChanged(..) => {
                fx.invalidate(Provenance::Nav);
                Handled::Yes
            }
            ScreenEvent::FocusMoved { .. } => {
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            // the tab row's motion: its capsules travel and its focused tab pops
            ScreenEvent::Tick(t) => {
                let (page, layout) = self.header(cx.measure);
                let focused = if self.tabs && holds { i32::from(self.recs) } else { -1 };
                PageHeader::step(&layout, page.selected(&layout), focused, &mut self.hcaps, &mut self.hpop, t.dt());
                Handled::No
            }
            // OK on a control commits as a press (or, by pointer, an activation)
            ScreenEvent::Activate(e) if *e == ELEM => self.key_press(Key::Ok, fx),
            ScreenEvent::Activate(e) if *e != ELEM && *e < plx_ui::dispatch::STRIP_BASE => self.pick(*e, holds, fx),
            ScreenEvent::PressCommit(_) if holds => self.key_press(Key::Ok, fx),
            ScreenEvent::PressHold(_) if holds && (self.tabs || self.moving || self.on_video || self.record.is_some()) => Handled::Yes,
            // BACK in the recording page goes up a level, and from its first back to the guide
            ScreenEvent::Input(input) if holds && self.record.is_some() && matches!(input.kind, InputKind::Key { key: Key::Back, edge: Edge::Down, .. }) =>
                self.record_input(fx, |view, _, _| view.back()),
            // Back puts a carried channel down rather than leaving the page
            ScreenEvent::Input(input) if holds && self.moving && matches!(input.kind, InputKind::Key { key: Key::Back, edge: Edge::Down, .. }) => {
                self.moving = false;
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            // BACK on the guide opens the sidebar, the page staying as it is; BACK again (the sidebar holds focus) is the
            // container's, which goes Home
            ScreenEvent::Input(input) if holds && matches!(input.kind, InputKind::Key { key: Key::Back, edge: Edge::Down, .. }) => {
                fx.push(Fx::Deliver(MachineId::Instance(self.instance), Delivery::Screen(ScreenEvent::Enter(Enter::Fresh {
                    focus: FocusTarget::ContainerGroup(plx_ui::containers::tabs::STRIP) }))));
                Handled::Yes
            }
            // BACK with the sidebar holding focus leaves for Home, which is then the selected page
            ScreenEvent::Input(input) if matches!(input.kind, InputKind::Key { key: Key::Back, edge: Edge::Down, .. })
                && cx.focus.current.is_some_and(|k| k.entry == self.entry && k.elem >= plx_ui::dispatch::STRIP_BASE) => {
                fx.push(Fx::App(AppFx::LiveTv(LiveTvOut::BackToHome)));
                Handled::Yes
            }
            ScreenEvent::PressHold(_) if holds && self.recs => {
                self.open_rule(fx);
                Handled::Yes
            }
            ScreenEvent::PressHold(_) if holds => {
                // REC, INFO or a held OK: the recording page, for a programme that is on now too
                self.record_focused(fx);
                Handled::Yes
            }
            // a colour key (red, green, yellow, blue) on the grid picks the focused channel up; again, it is dropped
            ScreenEvent::Input(input) if holds && !self.tabs && !self.recs && self.record.is_none() && matches!(input.kind,
                InputKind::Key { wcode, edge: Edge::Down, .. } if is_colour_key(wcode)) => {
                if !self.model.rows.is_empty() {
                    self.moving = !self.moving;
                    fx.invalidate(Provenance::Input);
                }
                Handled::Yes
            }
            // (a key the guide has no use for is logged once, to learn what the remote sends)
            ScreenEvent::Input(input) if holds && matches!(input.kind, InputKind::Key { key: Key::Other, wcode, edge: Edge::Down, .. }
                if { plx_base::eventlog::log(&format!("livetv: unused key wcode={wcode}")); false }) => Handled::No,
            ScreenEvent::Input(input) if holds => match input.kind {
                InputKind::Key { key, edge: Edge::Down | Edge::Repeat, at_edge: false, .. }
                    if matches!(key, Key::Up | Key::Down | Key::Left | Key::Right) => self.key_press(key, fx),
                _ => Handled::No,
            },
            _ => Handled::No,
        }
    }
}

impl<H: ContentLike> Focusable<H> for LiveTvScreen {
    fn groups(&self, _: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        out.push(GroupSpec {
            id: GROUP,
            kind: GroupKind::Row { wrap: false },
            seat: Seat::First,
            reachable: AxisMask::BOTH,
            // Left from the guide's first column crosses to the sidebar
            edge: [EdgeRule::Stop, EdgeRule::Stop, EdgeRule::Geometric, EdgeRule::Stop],
            extent: Rect::new(X0, GRID_Y, RIGHT - X0, ROW_H),
            len: 1,
            elem: ElemKind::Control,
        });
    }
    fn group_of(&self, elem: &u32, _: &Cx<'_, H>) -> Option<GroupId> {
        (*elem == ELEM).then_some(GROUP)
    }
    fn neighbour(&self, _: FocusKey<u32>, _: Dir, _: &Cx<'_, H>) -> Step<u32> {
        Step::Edge
    }
    fn place(&self, elem: &u32, _: &Cx<'_, H>, _: At) -> Option<Placed> {
        if *elem != ELEM { return None; }
        let rect = self.focus_rect();
        Some(Placed { rect, rest_rect: rect, clip: Rect::FULL, index: Some(0) })
    }
    fn reconcile(&self, _: FocusKey<u32>, _: &Cx<'_, H>) -> FocusKey<u32> {
        FocusKey { entry: self.entry, elem: ELEM }
    }
    fn seat(&self, _: GroupId, _: Placed, _: &Cx<'_, H>) -> FocusKey<u32> {
        FocusKey { entry: self.entry, elem: ELEM }
    }
}

impl<H: ContentLike> Screen<H> for LiveTvScreen {
    fn name(&self) -> &'static str {
        Self::WORD
    }
    fn state(&self) -> &dyn LogicalState {
        self
    }
    fn crumb(&self, _: &Cx<'_, H>) -> Option<std::borrow::Cow<'_, str>> {
        None
    }
    fn prepare(&mut self, _: &mut plx_ui::frame::Budget, _: &Cx<'_, H>) {}
    fn draw(&mut self, f: &mut DrawFrame<'_, '_, H>) {
        let p = f.painter.alpha(f.page_alpha);
        // a live channel playing: its video shows through a hole in the ground, top right
        let video = self.model.video && self.model.status == LiveStatus::Ready;
        // an owned page clears its own frame: through, over a playing channel's picture, else to the app ground
        if video {
            plx_gfx::gfx::frame_clear_through();
        } else {
            plx_gfx::gfx::frame_clear(theme::CLEAR_RGB().0, theme::CLEAR_RGB().1, theme::CLEAR_RGB().2);
        }
        if video {
            // the page is drawn that far right of screen space; the box stands in screen space
            let mut hole = Self::video_box();
            hole.x -= plx_ui::widgets::PAGE_SHIFT_CLOSED;
            let (sw, sh) = (plx_ui::consts::SCR_W, plx_ui::consts::SCR_H);
            let g = theme::SURFACE_APP();
            p.rrect(Rect::new(-200.0, 0.0, sw + 400.0, hole.y), 0.0, 0.0, g);
            p.rrect(Rect::new(-200.0, hole.y + hole.h, sw + 400.0, sh - hole.y - hole.h), 0.0, 0.0, g);
            p.rrect(Rect::new(-200.0, hole.y, 200.0 + hole.x, hole.h), 0.0, 0.0, g);
            p.rrect(Rect::new(hole.x + hole.w, hole.y, sw - hole.x - hole.w + 200.0, hole.h), 0.0, 0.0, g);
            if self.on_video {
                // focused: a frame around the picture; OK takes it full screen
                let (t, a) = (4.0, theme::RAIL_CURRENT());
                p.rrect(Rect::new(hole.x - t, hole.y - t, hole.w + 2.0 * t, t), 0.0, 0.0, a);
                p.rrect(Rect::new(hole.x - t, hole.y + hole.h, hole.w + 2.0 * t, t), 0.0, 0.0, a);
                p.rrect(Rect::new(hole.x - t, hole.y, t, hole.h), 0.0, 0.0, a);
                p.rrect(Rect::new(hole.x + hole.w, hole.y, t, hole.h), 0.0, 0.0, a);
            }
        } else {
            p.rrect(Rect::new(-200.0, 0.0, plx_ui::consts::SCR_W + 400.0, plx_ui::consts::SCR_H), 0.0, 0.0, theme::SURFACE_APP());
        }
        if self.model.status != LiveStatus::Ready || self.model.rows.is_empty() {
            self.draw_status(p);
            return;
        }
        let holds = f.focus.current.is_some_and(|k| k.entry == self.entry && k.elem == ELEM);
        if let Some(view) = &self.record {
            view.draw(p, holds, &self.model, self.now, video, f.measure);
            self.record_stops(f, p, video);
            return;
        }
        {
            let (page, layout) = self.header(f.measure);
            page.draw_with(p, &layout, &self.hcaps, self.hpop.scale_with(0, f.press), None, &HeaderSwap::new());
        }
        self.record_stops(f, p, video);
        if self.recs {
            self.draw_recs(p, holds && !self.tabs, f.measure);
            return;
        }
        if !video { self.draw_art(p); }
        self.draw_details(p, f.measure);
        self.draw_ruler(p);
        self.draw_grid(p, holds && !self.tabs);
        if self.moving {
            Self::text(p, "Moving this channel: Up / Down to place it, OK to drop it", LEFT, RULER_Y - 22.0, theme::size::MICRO, theme::TEXT_SECONDARY(), 0, 1200.0);
        }
    }
    fn render(&self) -> RenderStrategy {
        RenderStrategy::Page
    }
    fn focus_source(&self) -> FocusSource {
        FocusSource::Engine
    }
    fn hit_source(&self) -> HitSource {
        HitSource::Engine
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    /// An airing with more than an hour left reads in hours and minutes, not "107m left".
    #[test]
    fn time_left_reads_in_hours_and_minutes_past_an_hour() {
        let _g = plx_platform::i18n::language_on_this_thread_for_test(plx_platform::i18n::Preference::En);
        assert_eq!(time_left_label(NOW + 107 * 60, NOW), "1h 47m left");
        assert_eq!(time_left_label(NOW + 47 * 60, NOW), "47m left");
        assert_eq!(time_left_label(NOW + 47 * 60 - 20, NOW), "47m left", "rounded up to the minute");
    }

    fn row(id: &str) -> LiveRow {
        LiveRow {
            id: id.to_owned(),
            number: id.to_owned(),
            title: format!("Channel {id}"),
            slots: vec![LiveSlot { begins: NOW - 600, ends: NOW + 1_800, title: format!("Show on {id}"), ..Default::default() }],
            ..Default::default()
        }
    }

    fn model(n: usize, playing: Option<&str>) -> LiveTvModel {
        LiveTvModel {
            status: LiveStatus::Ready,
            rows: (0..n).map(|i| row(&format!("ch{i}"))).collect(),
            video: playing.is_some(),
            playing: playing.map(str::to_owned),
            ..Default::default()
        }
    }

    fn screen() -> LiveTvScreen {
        LiveTvScreen::new(EntryId(0), InstanceId(0))
    }

    fn selected_id(s: &LiveTvScreen) -> String {
        s.focused().map(|(r, _)| r.id.clone()).unwrap_or_default()
    }

    #[test]
    fn opens_on_the_channel_that_is_playing() {
        let mut s = screen();
        s.input(model(8, Some("ch3")), NOW);
        assert_eq!(selected_id(&s), "ch3", "the playing channel is the selected one from the first frame");
    }

    #[test]
    fn a_playing_channel_below_the_fold_is_scrolled_into_view_at_once() {
        let n = rows_visible() * 3;
        let mut s = screen();
        s.input(model(n, Some(&format!("ch{}", n - 2))), NOW);
        assert_eq!(selected_id(&s), format!("ch{}", n - 2));
        assert!(s.first_row <= s.row && s.row < s.first_row + rows_visible(), "the selected row is on screen: first {} row {}", s.first_row, s.row);
    }

    #[test]
    fn with_nothing_playing_the_first_channel_is_selected() {
        let mut s = screen();
        s.input(model(8, None), NOW);
        assert_eq!(selected_id(&s), "ch0");
        assert_eq!(s.first_row, 0);
    }

    #[test]
    fn a_playing_channel_the_guide_does_not_list_leaves_the_first_selected() {
        let mut s = screen();
        s.input(model(8, Some("gone")), NOW);
        assert_eq!(selected_id(&s), "ch0");
    }

    #[test]
    fn a_later_refresh_does_not_pull_the_selection_back_to_the_playing_channel() {
        let mut s = screen();
        s.input(model(8, Some("ch3")), NOW);
        s.row = 5;
        s.input(model(8, Some("ch3")), NOW + 60);
        assert_eq!(selected_id(&s), "ch5", "the viewer has moved on; a refresh keeps their place");
    }

    /// Half-hour programmes back to back on every channel, from an hour before `now` to six hours
    /// after it: what the application hands the page once the listings have been loaded again.
    fn listings(now: i64) -> LiveTvModel {
        let from = (now / HALF_HOUR) * HALF_HOUR - 3600;
        let slots: Vec<LiveSlot> = (0..14).map(|i| from + i * HALF_HOUR).filter(|b| b + HALF_HOUR > now - 3600)
            .map(|b| LiveSlot { begins: b, ends: b + HALF_HOUR, title: format!("Show at {b}"), ..Default::default() }).collect();
        let mut m = model(8, Some("ch3"));
        for r in &mut m.rows { r.slots = slots.clone(); }
        m
    }

    /// The window starts at the half hour in progress, and the programme on now is selected.
    fn assert_at_now(s: &LiveTvScreen, now: i64) {
        assert_eq!(s.window, (now / HALF_HOUR) * HALF_HOUR, "the ruler starts at the current half hour");
        let (_, slot) = s.focused().expect("a programme is selected");
        assert!(slot.begins <= now && now < slot.ends, "what is on now is selected, not {}", slot.title);
    }

    #[test]
    fn after_hours_of_playback_the_guide_stands_at_the_current_time() {
        let mut s = screen();
        s.input(listings(NOW), NOW);
        // the page is not fed while the player covers it; the listings are loaded again meanwhile, and
        // the programme that was selected is no longer in them
        let later = NOW + 5 * 3600 + 600;
        s.input(listings(later), later);
        assert_eq!(selected_id(&s), "ch3");
        assert_at_now(&s, later);
    }

    #[test]
    fn the_open_guide_moves_on_with_the_half_hour() {
        let mut s = screen();
        // one long film on the selected channel: it stays selected across the half hour
        let mut m = listings(NOW);
        m.rows[3].slots = vec![LiveSlot { begins: NOW - 600, ends: NOW + 3 * 3600, title: "Film".into(), ..Default::default() }];
        s.input(m.clone(), NOW);
        let later = NOW + HALF_HOUR + 60;
        assert!(s.input(m, later), "the page is drawn again");
        assert_at_now(&s, later);
    }

    #[test]
    fn a_guide_browsed_ahead_stays_where_it_is() {
        let mut s = screen();
        s.input(listings(NOW), NOW);
        s.slot += 8;
        s.follow();
        let (window, begins) = (s.window, s.focused().unwrap().1.begins);
        assert!(window > NOW + 3600);
        s.input(listings(NOW + HALF_HOUR), NOW + HALF_HOUR);
        assert_eq!((s.window, s.focused().unwrap().1.begins), (window, begins));
    }

    /// Two recordings lined up on different days, and three rules.
    fn with_recs() -> LiveTvScreen {
        let rec = |id: &str, kind, begins, rule: &str| LiveRec { id: id.into(), kind, begins, rule: rule.into(), guid: format!("g{id}"), show: format!("g{id}"), title: format!("t{id}{rule}"), ..Default::default() };
        let mut s = screen();
        let mut m = model(3, None);
        m.recs = vec![rec("1", RecKind::Series, 0, ""), rec("2", RecKind::Film, 0, ""), rec("3", RecKind::Episode, 0, ""),
            rec("", RecKind::Scheduled, NOW + 3_600, "2"), rec("", RecKind::Scheduled, NOW + 3 * 86_400, "1")];
        s.input(m, NOW);
        s.show_recs();
        s
    }

    #[test]
    fn a_line_of_the_schedule_opens_the_rule_it_comes_from() {
        let mut s = with_recs();
        assert_eq!(s.focused_rule().map(|r| r.id), Some("2".into()));
        s.rec_sel = 1;
        assert_eq!(s.focused_rule().map(|r| r.id), Some("1".into()));
        s.in_rules = true;
        s.rule_sel = 2;
        assert_eq!(s.focused_rule().map(|r| r.id), Some("3".into()));
    }

    #[test]
    fn each_day_is_named_once_and_its_lines_do_not_overlap() {
        let s = with_recs();
        let lines = s.rec_lines(0);
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| !l.2.is_empty()), "two days, two headings");
        assert!(lines[0].1 + REC_H + DAY_H <= lines[1].1);
    }

    /// Nothing to press, in the lists or the recording page, stands under a playing channel's box.
    #[test]
    fn nothing_stands_under_the_video_box() {
        let clear = |what: &str, r: Rect| {
            let b = LiveTvScreen::video_box();
            let x = r.x + plx_ui::widgets::PAGE_SHIFT_CLOSED;
            assert!(x + r.w <= b.x || r.y >= b.y + b.h + 16.0, "{what}: {r:?} is under the box {b:?}");
        };
        let mut s = with_recs();
        s.model.video = true;
        for (i, _) in s.rules().enumerate() { clear("a rule", s.rule_rect(i)); }
        let mut m = s.model.clone();
        let choices: Vec<(String, String)> = (0..12).map(|i| (i.to_string(), i.to_string())).collect();
        m.form = Some(RecordForm { show: "s".into(), episode: "e".into(), choices: vec![RecordChoice { kind: RecKind::Episode,
            options: vec![RecordOption { id: "minVideoQuality".into(), value: "0".into(), choices }] }], ..Default::default() });
        let mut view = RecordView::new(RecordSubject { show: "s".into(), episode: "e".into(), ..Default::default() });
        for keys in [&[][..], &[Key::Down, Key::Ok][..]] {
            for k in keys { view.key(*k, &m, &mut Vec::new()); }
            let stops = view.stops(&m);
            assert!(stops.len() > 1);
            for (code, r) in stops {
                clear(&format!("stop {code:x}"), r);
                assert!(r.y + r.h <= plx_ui::consts::SCR_H - 40.0, "stop {code:x} runs off the screen: {r:?}");
            }
        }
    }

    #[test]
    fn with_nothing_lined_up_focus_is_on_the_rules() {
        let mut s = with_recs();
        let mut m = model(3, None);
        m.recs = s.model.recs.iter().filter(|r| r.kind != RecKind::Scheduled).cloned().collect();
        s.input(m, NOW);
        assert!(s.on_rules());
        assert_eq!(s.focused_rule().map(|r| r.id), Some("1".into()));
    }

    /// A host with no stores: the page is fed by hand.
    struct Bare;
    impl crate::registry::ScreenInputsLike for Bare {
        fn screen_inputs<'a>(_: &Cx<'a, Self>) -> &'a crate::registry::ScreenInputs { crate::registry::caption_fixture() }
    }
    impl plx_machine::machine::Host for Bare {
        type Arg = crate::registry::SettingsPage;
        type Fx = AppFx;
        type Msg = crate::registry::AppMsg;
        type Elem = u32;
        type Views<'a> = ();
        type Init = crate::registry::NoInit;
        type Memory = crate::registry::PageMemory;
    }

    /// REC (INFO and a held OK too) on whatever has focus: what the page asked the application for.
    fn rec(s: &mut LiveTvScreen) -> Vec<LiveTvOut> {
        let cx: Cx<'_, Bare> = Cx {
            views: (),
            tick: plx_machine::machine::Tick { ms: 0, dt_us: 16_667 },
            measure: &plx_ui::fixture::FixtureMeasure,
            press: Default::default(),
            focus: plx_machine::machine::FocusRead { current: Some(FocusKey { entry: EntryId(0), elem: ELEM }), ..Default::default() },
            owner: plx_machine::machine::InputOwner::Entry(EntryId(0)),
        };
        let mut present = plx_machine::present::Present::new();
        let mut out = Vec::new();
        let mut fx = Effects::new(&mut out, MachineId::Instance(InstanceId(0)), &mut present);
        Machine::<Bare>::step(s, &ScreenEvent::PressHold(plx_machine::machine::PressId(1)), &cx, &mut fx);
        out.into_iter().filter_map(|e| match e.fx { Fx::App(AppFx::LiveTv(o)) => Some(o), _ => None }).collect()
    }

    /// REC on a programme that has already started: the recording page, and nothing recorded until it is asked for there.
    #[test]
    fn rec_on_a_programme_that_is_on_now_opens_its_recording_page() {
        let mut s = screen();
        let mut m = model(3, None);
        m.rows[0].slots[0].record_guid = "show".into();
        m.rows[0].slots[0].episode_guid = "ep".into();
        s.input(m, NOW);
        assert_eq!(rec(&mut s), [LiveTvOut::OpenRecord { show: "show".into(), episode: "ep".into() }]);
        assert!(s.record.is_some());
        assert_eq!(rec(&mut s), [], "pressed again there, it neither records nor steps on");
    }

    #[test]
    fn rec_on_a_line_of_recordings_opens_it_and_does_not_end_it() {
        let mut s = with_recs();
        s.in_rules = true;
        assert_eq!(rec(&mut s), [LiveTvOut::OpenRecord { show: "g1".into(), episode: String::new() }]);
    }

    #[test]
    fn rec_on_a_programme_without_a_guid_says_so() {
        let mut s = screen();
        s.input(model(3, None), NOW);
        assert_eq!(rec(&mut s), [LiveTvOut::NoRecord]);
        assert!(s.record.is_none());
    }

    #[test]
    fn back_is_the_recording_pages_while_it_is_open() {
        let mut s = screen();
        assert!(s.at_rest());
        s.record = Some(RecordView::new(RecordSubject::default()));
        assert!(!s.at_rest(), "BACK there goes back to the guide, not out of it");
    }
}
