//! Amber: the recording page - what to record of a programme (this episode, its series, a film), and how.
//!
//! A view inside the guide's page rather than a page of its own: a channel playing in the guide's box ends when
//! another page takes over, and setting up a recording is no reason to stop watching. It has three levels: CHOOSE
//! (the cards, and the settings people change most under them), OPTIONS (every setting of the choice, beside what is
//! coming up) and PICK (the values of one setting, in the same place). BACK goes up one level at a time.
//!
//! It owns no data: the settings are the server's own (`RecordForm`, read by the application when the page asks with
//! [`LiveTvOut::OpenRecord`]); a press leaves as a [`LiveTvOut`].

use super::{LiveTvModel, LiveTvOut, RecKind, LEFT, REC_RED, RIGHT};
use plx_machine::machine::Key;
use plx_ui::icons::{self, Icon};
use plx_ui::{theme, Painter, Rect};

/// The programme a recording is set up for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordSubject {
    /// What a series rule is made for (a film's own guid); empty when unknown.
    pub show: String,
    /// The airing's own guid; empty when only the series is known, equal to `show` for a film.
    pub episode: String,
    pub title: String,
    pub subtitle: String,
    /// "S4 E3 · 22m · M"
    pub meta: String,
    pub summary: String,
    pub channel: String,
    /// Unix seconds; 0 when it was opened from a rule, not from an airing.
    pub begins: i64,
    pub ends: i64,
    pub art: String,
    pub poster: String,
}

impl RecordSubject {
    fn film(&self) -> bool { !self.show.is_empty() && self.show == self.episode }
}

/// What the server offers for one programme.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordForm {
    pub show: String,
    pub episode: String,
    pub choices: Vec<RecordChoice>,
    /// The show's coming airings, soonest first.
    pub airings: Vec<RecordAiring>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordChoice {
    pub kind: RecKind,
    pub options: Vec<RecordOption>,
}

/// One setting: the server's id for it, its value, and what it may be (`(value, the server's words)`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordOption {
    pub id: String,
    pub value: String,
    pub choices: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordAiring {
    pub begins: i64,
    pub title: String,
    pub channel: String,
    pub channel_title: String,
    pub thumb: String,
    /// The server has lined this one up.
    pub scheduled: bool,
    /// The server counts it as new, not a repeat.
    pub new: bool,
}

/// The setting that is the application's, not the server's: the library a recording is saved to.
pub const LIBRARY: &str = "library";
const EPISODES: &str = "onlyNewAirings";
const NONE_NEW: &str = "None of the coming episodes are marked as new, so this may not record anything. Set Episodes to \"New and repeats\" to include them.";
const NONE_MATCH: &str = "None of the coming episodes match these options, so nothing is lined up yet.";
const CHANNEL: &str = "lineupChannel";
const TIMESLOT: &str = "startTimeslot";
const EARLY: &str = "startOffsetMinutes";
const LATE: &str = "endOffsetMinutes";
/// Minutes offered for a free number.
const MINUTES: [i64; 7] = [0, 1, 2, 5, 10, 15, 30];

/// A setting as the page offers it, in the page's words.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Offer {
    id: String,
    name: &'static str,
    help: &'static str,
    value: String,
    choices: Vec<(String, String)>,
}

impl Offer {
    fn shown(&self) -> &str {
        self.choices.iter().find(|(v, _)| *v == self.value).map_or(self.value.as_str(), |(_, l)| l.as_str())
    }
}

/// Every setting the page offers, in its order: `(the server's id, the page's name, what it does, offered for one recording too)`.
const OFFERED: [(&str, &str, &str, bool); 10] = [
    (EPISODES, "Episodes", "Repeats are episodes that have been on before.", false),
    ("autoDeletionItemPolicyUnwatchedLibrary", "Keep", "How many episodes you haven't watched to hold on to. Older ones are deleted.", false),
    ("autoDeletionItemPolicyWatchedLibrary", "Delete after watching", "When an episode is deleted once it has been watched.", false),
    (CHANNEL, "Channel", "Record from one channel only.", false),
    (TIMESLOT, "Time", "Record at one time of day only.", false),
    (EARLY, "Start early", "For programmes that begin before the guide says.", true),
    (LATE, "Finish late", "For programmes that run over.", true),
    ("minVideoQuality", "Picture", "HD only skips a programme that is not on in HD.", true),
    ("comskipMethod", "Adverts", "Finding adverts can take the server a long time.", false),
    (LIBRARY, "Save to", "The library the recording is added to.", true),
];

/// The page's words for a value; the server's own for one it does not know.
fn words(id: &str, value: &str, server: &str) -> String {
    let minutes = |zero: &str, side: &str| match value.parse::<i64>() {
        Ok(0) => zero.to_owned(),
        Ok(n) => format!("{n} min {side}"),
        Err(_) => value.to_owned(),
    };
    match (id, value) {
        (EPISODES, "0") => "New and repeats".into(),
        (EPISODES, "1") => "New only".into(),
        ("autoDeletionItemPolicyUnwatchedLibrary", "1") => "Latest episode only".into(),
        ("autoDeletionItemPolicyUnwatchedLibrary", v) if v.starts_with('-') => format!("Added in the past {} days", &v[1..]),
        ("autoDeletionItemPolicyWatchedLibrary", "100") => "At the next library refresh".into(),
        (CHANNEL, "") => "Any channel".into(),
        (TIMESLOT, "-1") => "Any time".into(),
        (EARLY, _) => minutes("On time", "early"),
        (LATE, _) => minutes("On time", "late"),
        ("comskipMethod", "-1") => "As the server is set".into(),
        ("comskipMethod", "0") => "Leave them in".into(),
        ("comskipMethod", "1") => "Cut them out".into(),
        ("comskipMethod", "2") => "Mark them to skip".into(),
        _ if !server.is_empty() => server.to_owned(),
        _ => value.to_owned(),
    }
}

/// `options` as the page offers them for `kind`. `ruled`: the rule exists, and its library can no longer be chosen.
fn offers(kind: RecKind, options: &[RecordOption], ruled: bool) -> Vec<Offer> {
    OFFERED.iter().filter(|(id, _, _, single)| (*single || kind == RecKind::Series) && !(ruled && *id == LIBRARY)).filter_map(|(id, name, help, _)| {
        let o = options.iter().find(|o| o.id == *id)?;
        let mut choices: Vec<(String, String)> = o.choices.iter().map(|(v, l)| (v.clone(), words(id, v, l))).collect();
        if choices.is_empty() {
            if *id != EARLY && *id != LATE { return None; }
            let mut at = MINUTES.to_vec();
            at.extend(o.value.parse::<i64>().ok().filter(|v| !MINUTES.contains(v)));
            at.sort_unstable();
            choices = at.into_iter().map(|m| (m.to_string(), words(id, &m.to_string(), ""))).collect();
        }
        Some(Offer { id: (*id).to_owned(), name, help, value: o.value.clone(), choices })
    }).collect()
}

/// What a card does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act { Record(RecKind), Options, Stop }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Choose,
    Options,
    /// One setting's values. `from_card`: opened from CHOOSE, where BACK returns.
    Pick { from_card: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot { Card(usize), Tile(usize) }

/// What a key came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Stay,
    /// Not the page's key: Left from its first column is the sidebar's.
    Pass,
    Close,
}

pub(super) struct RecordView {
    pub(super) subject: RecordSubject,
    level: Level,
    spot: Spot,
    /// The card last focused: whose settings are shown under the cards, and where Up returns.
    card: usize,
    row: usize,
    /// OPTIONS: focus is on the record button, right of the settings.
    side: bool,
    value: usize,
    /// What was changed before anything is recorded.
    edits: Vec<(RecKind, String, String)>,
}

const CARD_W: f32 = 520.0;
const CARD_H: f32 = 136.0;
const CARD_GAP: f32 = 28.0;
const CARDS_Y: f32 = 490.0;
const TILES_Y: f32 = 756.0;
const TILE_H: f32 = 120.0;
const TILE_GAP: f32 = 24.0;
const TILES: usize = 4;
const LIST_Y: f32 = 268.0;
const ROW_H: f32 = 62.0;
const ROW_PITCH: f32 = 72.0;
const LIST_W: f32 = 800.0;
const SIDE_X: f32 = LEFT + LIST_W + 72.0;
const PICK_Y: f32 = 400.0;
const PICKS: usize = 8;
const AIR_H: f32 = 92.0;
const AIR_PITCH: f32 = 104.0;
const BUTTON_Y: f32 = 816.0;

/// The pointer's codes, below the guide's own marker bits.
const P_TILE: u32 = 0x100;
const P_ROW: u32 = 0x200;
const P_SIDE: u32 = 0x300;
const P_VALUE: u32 = 0x400;

fn days_from_civil([y, m, d]: [i32; 3]) -> i64 {
    let (y, m, d) = (i64::from(y) - i64::from(m <= 2), i64::from(m), i64::from(d));
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// "Tonight", "Tomorrow", "Thursday": the day `date` (at `hour`) is, seen from `today`.
fn day_word(date: [i32; 3], hour: i32, today: [i32; 3]) -> String {
    let (d, t) = (days_from_civil(date), days_from_civil(today));
    match d - t {
        0 if hour >= 17 => "Tonight".into(),
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        2..=6 => ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][(d + 4).rem_euclid(7) as usize].into(),
        _ => plx_platform::i18n::current().month_day(date[1] as u8, date[2] as u8, plx_platform::i18n::MonthWidth::Long).unwrap_or_default(),
    }
}

pub(super) fn clock(t: i64) -> String {
    let hm = plx_platform::i18n::local_clock_time(t).unwrap_or([0, 0]);
    plx_platform::i18n::current().time_of_day(hm).unwrap_or_default().replace('\u{202f}', " ")
}

pub(super) fn day(t: i64, now: i64) -> String {
    let hour = plx_platform::i18n::local_clock_time(t).map_or(0, |h| h[0]);
    match (plx_platform::i18n::local_calendar_date(t), plx_platform::i18n::local_calendar_date(now)) {
        (Some(d), Some(n)) => day_word(d, hour, n),
        _ => String::new(),
    }
}

impl RecordView {
    pub(super) fn new(subject: RecordSubject) -> Self {
        Self { subject, level: Level::Choose, spot: Spot::Card(0), card: 0, row: 0, side: false, value: 0, edits: Vec::new() }
    }

    /// What the page asks the application for as it opens.
    pub(super) fn opening(&self) -> LiveTvOut {
        LiveTvOut::OpenRecord { show: self.subject.show.clone(), episode: self.subject.episode.clone() }
    }

    fn form<'a>(&self, model: &'a LiveTvModel) -> Option<&'a RecordForm> {
        model.form.as_ref().filter(|f| f.show == self.subject.show && f.episode == self.subject.episode)
    }

    /// The rule that records this now, its id and kind: the series' before the episode's own.
    fn rule(&self, model: &LiveTvModel) -> Option<(String, RecKind)> {
        let find = |guid: &str| model.recs.iter()
            .find(|r| !guid.is_empty() && r.kind != RecKind::Scheduled && r.guid == guid).map(|r| (r.id.clone(), r.kind));
        find(&self.subject.show).or_else(|| find(&self.subject.episode))
    }

    fn cards(&self, model: &LiveTvModel) -> Vec<Act> {
        match self.rule(model) {
            Some((_, kind)) => {
                let mut c = Vec::new();
                // only settings the server told us can be changed
                if self.form(model).is_some_and(|f| f.choices.iter().any(|c| c.kind == kind && !c.options.is_empty())) { c.push(Act::Options); }
                if kind == RecKind::Episode && !self.subject.show.is_empty() { c.push(Act::Record(RecKind::Series)); }
                c.push(Act::Stop);
                c
            }
            None if self.subject.film() => vec![Act::Record(RecKind::Film)],
            None => {
                let mut c = Vec::new();
                if !self.subject.episode.is_empty() { c.push(Act::Record(RecKind::Episode)); }
                if !self.subject.show.is_empty() { c.push(Act::Record(RecKind::Series)); }
                c
            }
        }
    }

    /// Whose settings are on show: the rule's, else those of the card last focused.
    fn kind(&self, model: &LiveTvModel) -> RecKind {
        if let Some((_, kind)) = self.rule(model) { return kind; }
        match self.cards(model).get(self.card) { Some(Act::Record(k)) => *k, _ => RecKind::Series }
    }

    fn offers(&self, model: &LiveTvModel, kind: RecKind) -> Vec<Offer> {
        let ruled = self.rule(model).is_some_and(|(_, k)| k == kind);
        let Some(choice) = self.form(model).and_then(|f| f.choices.iter().find(|c| c.kind == kind)) else { return Vec::new() };
        let mut list = offers(kind, &choice.options, ruled);
        if !ruled {
            for o in &mut list {
                if let Some((_, _, v)) = self.edits.iter().find(|(k, id, _)| *k == kind && *id == o.id) { o.value = v.clone(); }
            }
        }
        list
    }

    /// The tiles under the cards: the first settings of the choice, and the way to the rest when there are more.
    fn tiles(&self, model: &LiveTvModel) -> usize {
        if self.rule(model).is_some() { return 0; }
        self.offers(model, self.kind(model)).len().min(TILES)
    }

    /// Focus is never left on something that is no longer there (the form landed, a rule came or went).
    pub(super) fn settle(&mut self, model: &LiveTvModel) {
        let cards = self.cards(model).len();
        self.card = self.card.min(cards.saturating_sub(1));
        let tiles = self.tiles(model);
        self.spot = match self.spot {
            Spot::Card(i) => Spot::Card(i.min(cards.saturating_sub(1))),
            Spot::Tile(i) if tiles > 0 => Spot::Tile(i.min(tiles - 1)),
            Spot::Tile(_) => Spot::Card(self.card),
        };
        if self.level != Level::Choose {
            let offers = self.offers(model, self.kind(model));
            if offers.is_empty() { self.level = Level::Choose; return; }
            self.row = self.row.min(offers.len() - 1);
            self.value = self.value.min(offers[self.row].choices.len().saturating_sub(1));
            if self.rule(model).is_some() { self.side = false; }
        }
    }

    fn open_value(&mut self, model: &LiveTvModel, row: usize, from_card: bool) {
        let offers = self.offers(model, self.kind(model));
        let Some(o) = offers.get(row) else { return };
        self.row = row;
        self.value = o.choices.iter().position(|(v, _)| *v == o.value).unwrap_or(0);
        self.level = Level::Pick { from_card };
    }

    fn record(&self, kind: RecKind) -> LiveTvOut {
        LiveTvOut::SetRecord {
            kind, show: self.subject.show.clone(), episode: self.subject.episode.clone(), title: self.subject.title.clone(),
            settings: self.edits.iter().filter(|(k, _, _)| *k == kind).map(|(_, id, v)| (id.clone(), v.clone())).collect(),
        }
    }

    /// BACK: up one level, and out from the first.
    pub(super) fn back(&mut self) -> Outcome {
        self.level = match self.level {
            Level::Pick { from_card: false } => Level::Options,
            Level::Choose => return Outcome::Close,
            _ => Level::Choose,
        };
        Outcome::Stay
    }

    pub(super) fn key(&mut self, key: Key, model: &LiveTvModel, out: &mut Vec<LiveTvOut>) -> Outcome {
        self.settle(model);
        match self.level {
            Level::Choose => self.choose_key(key, model, out),
            Level::Options => self.options_key(key, model, out),
            Level::Pick { .. } => self.pick_key(key, model, out),
        }
    }

    fn choose_key(&mut self, key: Key, model: &LiveTvModel, out: &mut Vec<LiveTvOut>) -> Outcome {
        let cards = self.cards(model);
        match (key, self.spot) {
            (Key::Left, Spot::Card(0) | Spot::Tile(0)) => return Outcome::Pass,
            (Key::Left, Spot::Card(i)) => { self.card = i - 1; self.spot = Spot::Card(i - 1); }
            (Key::Left, Spot::Tile(i)) => self.spot = Spot::Tile(i - 1),
            (Key::Right, Spot::Card(i)) if i + 1 < cards.len() => { self.card = i + 1; self.spot = Spot::Card(i + 1); }
            (Key::Right, Spot::Tile(i)) if i + 1 < self.tiles(model) => self.spot = Spot::Tile(i + 1),
            (Key::Down, Spot::Card(i)) if self.tiles(model) > 0 => { self.card = i; self.spot = Spot::Tile(0); }
            (Key::Up, Spot::Tile(_)) => self.spot = Spot::Card(self.card),
            (Key::Ok, Spot::Card(i)) => match cards.get(i) {
                Some(Act::Record(kind)) => { out.push(self.record(*kind)); return Outcome::Close; }
                Some(Act::Options) => { self.level = Level::Options; self.row = 0; self.side = false; }
                Some(Act::Stop) => {
                    if let Some((id, _)) = self.rule(model) { out.push(LiveTvOut::CancelRule { id }); }
                    return Outcome::Close;
                }
                None => {}
            },
            (Key::Ok, Spot::Tile(i)) => {
                if self.more(model) > 0 && i == TILES - 1 { self.level = Level::Options; self.row = 0; self.side = false; }
                else { self.open_value(model, i, true); }
            }
            _ => {}
        }
        Outcome::Stay
    }

    /// How many settings the last tile stands for (0: it is a setting itself).
    fn more(&self, model: &LiveTvModel) -> usize {
        let n = self.offers(model, self.kind(model)).len();
        if n > TILES { n - (TILES - 1) } else { 0 }
    }

    fn options_key(&mut self, key: Key, model: &LiveTvModel, out: &mut Vec<LiveTvOut>) -> Outcome {
        let n = self.offers(model, self.kind(model)).len();
        match key {
            Key::Left if self.side => self.side = false,
            Key::Left => return Outcome::Pass,
            Key::Right => self.side = self.rule(model).is_none(),
            Key::Ok if self.side => { out.push(self.record(self.kind(model))); return Outcome::Close; }
            Key::Ok => self.open_value(model, self.row, false),
            Key::Up if !self.side => self.row = self.row.saturating_sub(1),
            Key::Down if !self.side => self.row = (self.row + 1).min(n.saturating_sub(1)),
            _ => {}
        }
        Outcome::Stay
    }

    fn pick_key(&mut self, key: Key, model: &LiveTvModel, out: &mut Vec<LiveTvOut>) -> Outcome {
        let kind = self.kind(model);
        let offers = self.offers(model, kind);
        let Some(o) = offers.get(self.row) else { return self.back() };
        match key {
            Key::Up => self.value = self.value.saturating_sub(1),
            Key::Down => self.value = (self.value + 1).min(o.choices.len().saturating_sub(1)),
            Key::Left => return self.back(),
            Key::Ok => {
                if let Some((v, _)) = o.choices.get(self.value).filter(|(v, _)| *v != o.value) {
                    match self.rule(model) {
                        Some((id, k)) if k == kind => out.push(LiveTvOut::EditRule { id, setting: o.id.clone(), value: v.clone() }),
                        _ => {
                            self.edits.retain(|(k, id, _)| !(*k == kind && *id == o.id));
                            self.edits.push((kind, o.id.clone(), v.clone()));
                        }
                    }
                }
                return self.back();
            }
            _ => {}
        }
        Outcome::Stay
    }

    /// The show's coming airings, held to the episodes, channel and time chosen.
    fn airings<'a>(&self, model: &'a LiveTvModel) -> Vec<&'a RecordAiring> {
        self.airings_of(model, self.offers(model, RecKind::Series).iter().any(|o| o.id == EPISODES && o.value == "1"))
    }

    fn airings_of<'a>(&self, model: &'a LiveTvModel, new_only: bool) -> Vec<&'a RecordAiring> {
        let offers = self.offers(model, RecKind::Series);
        let of = |id: &str| offers.iter().find(|o| o.id == id).map(|o| o.value.clone()).unwrap_or_default();
        let (channel, slot) = (of(CHANNEL), of(TIMESLOT).parse::<i64>().unwrap_or(-1));
        self.form(model).map_or_else(Vec::new, |f| f.airings.iter()
            // what the server has lined up is coming, however the guide marks it
            .filter(|a| !new_only || a.new || a.scheduled)
            .filter(|a| channel.is_empty() || a.channel == channel)
            .filter(|a| slot <= 0 || (a.begins - slot).rem_euclid(86_400) == 0).collect())
    }

    /// The show is coming up, but the options as they stand leave all of it out: what to say about that.
    fn unmatched(&self, model: &LiveTvModel) -> Option<&'static str> {
        if self.form(model).is_none_or(|f| f.airings.is_empty()) || !self.airings(model).is_empty() { return None; }
        Some(if self.airings_of(model, false).is_empty() { NONE_MATCH } else { NONE_NEW })
    }

    /// The pointer's stops: `(code, where)`.
    pub(super) fn stops(&self, model: &LiveTvModel) -> Vec<(u32, Rect)> {
        match self.level {
            Level::Choose => (0..self.cards(model).len()).map(|i| (i as u32, card_rect(i)))
                .chain((0..self.tiles(model)).map(|i| (P_TILE + i as u32, tile_rect(i)))).collect(),
            _ => {
                let offers = self.offers(model, self.kind(model));
                let mut out: Vec<(u32, Rect)> = (0..offers.len()).map(|i| (P_ROW + i as u32, row_rect(i))).collect();
                if matches!(self.level, Level::Pick { .. }) {
                    let n = offers.get(self.row).map_or(0, |o| o.choices.len());
                    let (first, most) = (self.first_value(n, picks(model)), picks(model));
                    out.extend((first..n.min(first + most)).map(|i| (P_VALUE + i as u32, value_rect(i - first, under_box(model)))));
                } else if self.rule(model).is_none() {
                    out.push((P_SIDE, button_rect()));
                }
                out
            }
        }
    }

    /// A click on one of [`Self::stops`]: focus goes there, and it answers as OK does.
    pub(super) fn pick(&mut self, code: u32, model: &LiveTvModel, out: &mut Vec<LiveTvOut>) -> Outcome {
        let i = (code & 0xff) as usize;
        match code & 0xf00 {
            P_TILE => self.spot = Spot::Tile(i),
            P_ROW => { self.level = Level::Options; self.side = false; self.row = i; }
            P_SIDE => self.side = true,
            P_VALUE => self.value = i,
            _ => { self.spot = Spot::Card(i); self.card = i; }
        }
        self.key(Key::Ok, model, out)
    }

    fn first_value(&self, n: usize, most: usize) -> usize {
        self.value.saturating_sub(most / 2).min(n.saturating_sub(most))
    }

    pub(super) fn focus_rect(&self) -> Rect {
        match (self.level, self.spot) {
            (Level::Choose, Spot::Card(i)) => card_rect(i),
            (Level::Choose, Spot::Tile(i)) => tile_rect(i),
            (Level::Options, _) if self.side => button_rect(),
            (Level::Options, _) => row_rect(self.row),
            // the values share the settings' column span; the exact row does not matter to the sidebar
            (Level::Pick { .. }, _) => value_rect(0, 0.0),
        }
    }

    pub(super) fn draw(&self, p: Painter, active: bool, model: &LiveTvModel, now: i64, video: bool, measure: &dyn plx_machine::machine::Measure) {
        match self.level {
            Level::Choose => self.draw_choose(p, active, model, now, video, measure),
            _ => self.draw_options(p, active, model, now, measure),
        }
    }

    fn draw_choose(&self, p: Painter, active: bool, model: &LiveTvModel, now: i64, video: bool, measure: &dyn plx_machine::machine::Measure) {
        let s = &self.subject;
        let cards = self.cards(model);
        let rule = self.rule(model);
        let text_w = if video { super::LiveTvScreen::video_box().x - plx_ui::widgets::PAGE_SHIFT_CLOSED - 48.0 - LEFT }
            else { self.draw_art(p, model, cards.len() > 2) - 48.0 - LEFT }.min(1040.0);
        text(p, &s.title, LEFT, 158.0, theme::size::DISPLAY, theme::TEXT_PRIMARY(), 1, text_w);
        let mut y = 216.0;
        if !s.subtitle.is_empty() {
            text(p, &s.subtitle, LEFT, y, theme::size::HEADLINE, theme::TEXT_PRIMARY(), 0, text_w);
            y += 48.0;
        }
        let when = if s.begins > 0 { format!("{}, {} - {}", day(s.begins, now), clock(s.begins), clock(s.ends)) } else { String::new() };
        let meta = [when.as_str(), s.channel.as_str(), s.meta.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("  \u{b7}  ");
        if !meta.is_empty() {
            text(p, &meta, LEFT, y, theme::size::LABEL, theme::TEXT_SECONDARY(), 0, text_w);
            y += 48.0;
        }
        if let Some((_, kind)) = &rule {
            dot(p, LEFT, y, 18.0, REC_RED);
            let line = match kind { RecKind::Series => "Recording the series", RecKind::Film => "Recording this film", _ => "Recording this episode" };
            text(p, line, LEFT + 32.0, y, theme::size::LABEL, theme::TEXT_PRIMARY(), 1, text_w - 32.0);
            y += 48.0;
        }
        let room = (((CARDS_Y - 40.0 - y) / 36.0).floor() as usize).min(3);
        for line in wrap(&s.summary, theme::size::LABEL, text_w, room, measure) {
            text(p, &line, LEFT, y, theme::size::LABEL, theme::TEXT_READING(), 0, text_w);
            y += 36.0;
        }
        for (i, act) in cards.iter().enumerate() {
            let (title, sub) = self.card_words(*act, model, now);
            card(p, card_rect(i), title, &sub, matches!(act, Act::Record(_)), active && self.spot == Spot::Card(i));
        }
        let kind = self.kind(model);
        if rule.is_some() {
            if kind == RecKind::Series { self.draw_airings(p, model, now, LEFT, CARDS_Y + CARD_H + 62.0, CARD_W * 2.0 + CARD_GAP, 3, measure); }
            return;
        }
        let head = match kind { RecKind::Series => "Options for the series", RecKind::Film => "Options for this film", _ => "Options for this episode" };
        text(p, head, LEFT, 712.0, theme::size::BODY, theme::TEXT_PRIMARY(), 1, 900.0);
        let offers = self.offers(model, kind);
        if offers.is_empty() {
            let line = if self.form(model).is_none() { "Reading the options from the server\u{2026}" } else { "The server's own settings will be used." };
            text(p, line, LEFT, TILES_Y + 24.0, theme::size::LABEL, theme::TEXT_SECONDARY(), 0, 1200.0);
        }
        if let Some(line) = self.unmatched(model).filter(|_| kind == RecKind::Series) {
            warning(p, line, LEFT, TILES_Y + TILE_H + 56.0, RIGHT - LEFT, measure);
        }
        let more = self.more(model);
        for (i, o) in offers.iter().take(TILES).enumerate() {
            let focused = active && self.spot == Spot::Tile(i);
            let r = tile_rect(i);
            p.rrect(r, 14.0, 14.0, face(focused));
            let (ink, sub) = inks(focused);
            let rest = format!("{more} more options");
            let (a, b) = if more > 0 && i == TILES - 1 { (rest.as_str(), "See all") } else { (o.name, o.shown()) };
            text(p, a, r.x + 28.0, r.y + 40.0, theme::size::CAPTION, sub, 0, r.w - 56.0);
            text(p, b, r.x + 28.0, r.y + 80.0, theme::size::BODY, ink, 1, r.w - 56.0);
        }
    }

    fn card_words(&self, act: Act, model: &LiveTvModel, now: i64) -> (&'static str, String) {
        let at = || if self.subject.begins > now { format!("{} at {}", day(self.subject.begins, now), clock(self.subject.begins)) }
            else if self.subject.ends > now { format!("On now, until {}", clock(self.subject.ends)) }
            else if self.subject.begins > 0 { "When it is on again".to_owned() } else { String::new() };
        match act {
            Act::Record(RecKind::Film) => ("Record this film", at()),
            Act::Record(RecKind::Series) => ("Record the series", match self.offers(model, RecKind::Series).iter().find(|o| o.id == EPISODES).map(|o| o.value.as_str()) {
                Some("0") => "New and repeat episodes".into(),
                Some("1") => "New episodes".into(),
                _ => "Every episode the server finds".into(),
            }),
            Act::Record(_) => ("Record this episode", at()),
            Act::Options => ("Change the options", if self.kind(model) == RecKind::Series { "Episodes, channel, how many to keep".into() } else { "Start early, finish late, picture".into() }),
            Act::Stop => ("Stop recording", "Recordings you have are kept".into()),
        }
    }

    /// The programme's picture: a landscape one fades out behind the text, a poster stands at the right. The x its text must stop at.
    fn draw_art(&self, p: Painter, model: &LiveTvModel, wide_cards: bool) -> f32 {
        let s = &self.subject;
        let path = if s.art.is_empty() { &s.poster } else { &s.art };
        if path.is_empty() { return RIGHT; }
        let (tex, iw, ih) = plx_ui::widgets::resolve_tex_wh_on(model.sid, path, 960, 960, 0);
        // three cards across leave the picture less height
        let h = if wide_cards { 306.0 } else { 460.0 };
        let slot = Rect::new(RIGHT - h * 2.0 / 3.0, 136.0, h * 2.0 / 3.0, h);
        if tex == 0 || iw <= 0.0 || ih <= 0.0 { return slot.x; }
        if iw / ih > 1.3 {
            let right = plx_ui::consts::SCR_W - plx_ui::widgets::PAGE_SHIFT_CLOSED;
            let r = Rect::new(right - 1100.0, 0.0, 1100.0, 620.0);
            p.tex_uv(tex, cover(r, iw, ih), r, 0.0, [1.0, 1.0, 1.0, 1.0]);
            let g = |a: f32| theme::with_a(theme::SURFACE_APP(), a);
            let mid = r.x + 420.0;
            // corners: top left, top right, bottom right, bottom left - across, then up from the foot
            p.grad4(Rect::new(r.x, r.y, 420.0, r.h), [g(1.0), g(0.72), g(0.72), g(1.0)]);
            p.grad4(Rect::new(mid, r.y, right - mid, r.h), [g(0.72), g(0.25), g(0.25), g(0.72)]);
            p.grad4(Rect::new(r.x, r.y + 280.0, r.w, r.h - 280.0), [g(0.0), g(0.0), g(1.0), g(1.0)]);
            return LEFT + 1088.0;
        }
        p.tex_uv(tex, cover(slot, iw, ih), slot, 16.0, [1.0, 1.0, 1.0, 1.0]);
        slot.x
    }

    fn draw_airings(&self, p: Painter, model: &LiveTvModel, now: i64, x: f32, y: f32, w: f32, most: usize, measure: &dyn plx_machine::machine::Measure) {
        text(p, "Coming up", x, y, theme::size::BODY, theme::TEXT_PRIMARY(), 1, w);
        let list = self.airings(model);
        if let Some(line) = self.unmatched(model) {
            warning(p, line, x, y + 58.0, w, measure);
        } else if list.is_empty() {
            let line = if self.form(model).is_none() { "Reading the guide\u{2026}" } else { "Nothing in the guide yet." };
            text(p, line, x, y + 58.0, theme::size::LABEL, theme::TEXT_SECONDARY(), 0, w);
        }
        for (i, a) in list.iter().take(most).enumerate() {
            let r = Rect::new(x, y + 32.0 + i as f32 * AIR_PITCH, w, AIR_H);
            let when = format!("{}, {}", day(a.begins, now), clock(a.begins));
            airing(p, r, model.sid, &a.thumb, &a.title, &joined(&when, &a.channel_title), if a.scheduled { "Will record" } else { "" }, false, measure);
        }
    }

    fn draw_options(&self, p: Painter, active: bool, model: &LiveTvModel, now: i64, measure: &dyn plx_machine::machine::Measure) {
        let kind = self.kind(model);
        let offers = self.offers(model, kind);
        let ruled = self.rule(model).is_some();
        let head = if kind == RecKind::Series { "Series options" } else { "Recording options" };
        text(p, head, LEFT, 150.0, theme::size::DISPLAY, theme::TEXT_PRIMARY(), 1, 1200.0);
        text(p, &self.subject.title, LEFT, 208.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 1200.0);
        let picking = matches!(self.level, Level::Pick { .. });
        for (i, o) in offers.iter().enumerate() {
            let focused = active && !picking && !self.side && i == self.row;
            let r = row_rect(i);
            line(p, r, o.name, o.shown(), focused, false, measure);
            if picking && i == self.row { p.rring(r, 12.0, 2.0, theme::with_a(theme::TEXT_PRIMARY(), 0.55)); }
        }
        let (w, down) = (RIGHT - SIDE_X, under_box(model));
        if picking {
            let Some(o) = offers.get(self.row) else { return };
            text(p, o.name, SIDE_X, LIST_Y + down + 20.0, theme::size::BODY, theme::TEXT_PRIMARY(), 1, w);
            for (i, l) in wrap(o.help, theme::size::CAPTION, w, 2, measure).iter().enumerate() {
                text(p, l, SIDE_X, LIST_Y + down + 60.0 + 32.0 * i as f32, theme::size::CAPTION, theme::TEXT_SECONDARY(), 0, w);
            }
            let n = o.choices.len();
            let most = picks(model);
            let first = self.first_value(n, most);
            for (i, (v, label)) in o.choices.iter().enumerate().skip(first).take(most) {
                line(p, value_rect(i - first, down), label, "", active && i == self.value, *v == o.value, measure);
            }
            if first + most < n {
                text(p, &format!("{} more below", n - first - most), SIDE_X, PICK_Y + down + most as f32 * ROW_PITCH + 14.0, theme::size::CAPTION, theme::TEXT_SECONDARY(), 0, w);
            }
            return;
        }
        if kind == RecKind::Series { self.draw_airings(p, model, now, SIDE_X, LIST_Y + down + 20.0, w, if model.video { 3 } else { 4 }, measure); }
        if ruled {
            let note = if model.note.is_empty() { "Changes are saved as you make them." } else { model.note.as_str() };
            text(p, note, SIDE_X, LIST_Y + 516.0, theme::size::CAPTION, theme::TEXT_SECONDARY(), 0, w);
        } else {
            let (title, sub) = self.card_words(Act::Record(kind), model, now);
            card(p, button_rect(), title, &sub, true, active && self.side);
        }
    }
    /// For the page's canonical state: the level and what is focused in it.
    pub(super) fn canon(&self) -> (u32, u32) {
        let at = match (self.level, self.spot) {
            (Level::Choose, Spot::Card(i)) => i as u32,
            (Level::Choose, Spot::Tile(i)) => P_TILE + i as u32,
            (Level::Options, _) if self.side => P_SIDE,
            (Level::Options, _) => P_ROW + self.row as u32,
            (Level::Pick { .. }, _) => P_VALUE + ((self.row as u32) << 12) + self.value as u32,
        };
        (match self.level { Level::Choose => 1, Level::Options => 2, Level::Pick { from_card: true } => 3, Level::Pick { .. } => 4 }, at)
    }
}

fn card_rect(i: usize) -> Rect { Rect::new(LEFT + i as f32 * (CARD_W + CARD_GAP), CARDS_Y, CARD_W, CARD_H) }
fn tile_rect(i: usize) -> Rect {
    let w = (RIGHT - LEFT - TILE_GAP * (TILES - 1) as f32) / TILES as f32;
    Rect::new(LEFT + i as f32 * (w + TILE_GAP), TILES_Y, w, TILE_H)
}
fn row_rect(i: usize) -> Rect { Rect::new(LEFT, LIST_Y + i as f32 * ROW_PITCH, LIST_W, ROW_H) }
/// `down`: the right column's shift ([`under_box`]).
fn value_rect(i: usize, down: f32) -> Rect { Rect::new(SIDE_X, PICK_Y + down + i as f32 * ROW_PITCH, RIGHT - SIDE_X, ROW_H) }
fn under_box(model: &LiveTvModel) -> f32 { if model.video { super::UNDER_BOX } else { 0.0 } }
/// How many values fit under each other.
fn picks(model: &LiveTvModel) -> usize { if model.video { PICKS - 1 } else { PICKS } }
fn button_rect() -> Rect { Rect::new(SIDE_X, BUTTON_Y, CARD_W, CARD_H) }

fn face(focused: bool) -> [f32; 4] {
    if focused { theme::ACCENT() } else { theme::with_a(theme::TEXT_PRIMARY(), 0.08) }
}
/// `(title, detail)`: on the accent both are its ink.
fn inks(focused: bool) -> ([f32; 4], [f32; 4]) {
    if focused { (theme::ACCENT_INK(), theme::ACCENT_INK()) } else { (theme::TEXT_PRIMARY(), theme::TEXT_SECONDARY()) }
}
fn text(p: Painter, s: &str, x: f32, cy: f32, sz: i32, ink: [f32; 4], bold: i32, max_w: f32) {
    super::LiveTvScreen::text(p, s, x, cy, sz, ink, bold, max_w);
}
fn dot(p: Painter, x: f32, cy: f32, d: f32, ink: [f32; 4]) {
    p.rrect(Rect::new(x, cy - d * 0.5, d, d), d * 0.5, d * 0.5, ink);
}
pub(super) fn joined(a: &str, b: &str) -> String {
    [a, b].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

/// A line to notice, its sign in front; wraps under itself.
fn warning(p: Painter, s: &str, x: f32, cy: f32, w: f32, measure: &dyn plx_machine::machine::Measure) {
    icons::draw(p, Icon::Alert, Rect::new(x, cy - 15.0, 30.0, 30.0), theme::TEXT_PRIMARY());
    for (i, l) in wrap(s, theme::size::LABEL, w - 50.0, 4, measure).iter().enumerate() {
        text(p, l, x + 50.0, cy + 36.0 * i as f32, theme::size::LABEL, theme::TEXT_PRIMARY(), 0, w - 50.0);
    }
}

fn card(p: Painter, r: Rect, title: &str, sub: &str, records: bool, focused: bool) {
    // an idle card may stand over the programme's picture: the ground goes under its film
    if !focused { p.rrect(r, 14.0, 14.0, theme::SURFACE_APP()); }
    p.rrect(r, 14.0, 14.0, face(focused));
    let (ink, detail) = inks(focused);
    let mut x = r.x + 32.0;
    if records {
        dot(p, x, r.y + r.h * 0.5, 22.0, if focused { theme::ACCENT_INK() } else { REC_RED });
        x += 46.0;
    }
    let w = r.x + r.w - 32.0 - x;
    if sub.is_empty() {
        text(p, title, x, r.y + r.h * 0.5, theme::size::HEADLINE, ink, 1, w);
    } else {
        text(p, title, x, r.y + 50.0, theme::size::HEADLINE, ink, 1, w);
        text(p, sub, x, r.y + 92.0, theme::size::CAPTION, detail, 0, w);
    }
}

/// One line of a list: its name at the left, its value (or a tick) at the right.
fn line(p: Painter, r: Rect, name: &str, value: &str, focused: bool, ticked: bool, measure: &dyn plx_machine::machine::Measure) {
    p.rrect(r, 12.0, 12.0, face(focused));
    let (ink, detail) = inks(focused);
    let cy = r.y + r.h * 0.5;
    let mut right = r.x + r.w - 28.0;
    if ticked {
        icons::draw(p, Icon::Check, Rect::new(right - 26.0, cy - 13.0, 26.0, 26.0), ink);
        right -= 46.0;
    }
    let left = r.x + 28.0;
    if !value.is_empty() {
        let w = width(value, theme::size::LABEL, measure).min((r.w - 56.0) * 0.6);
        text(p, value, right - w, cy, theme::size::LABEL, detail, 0, w + 2.0);
        right -= w + 24.0;
    }
    text(p, name, left, cy, theme::size::LABEL, ink, i32::from(focused), right - left);
}

/// One airing: its picture in its own shape, what it is, when and where, and what will happen to it.
#[allow(clippy::too_many_arguments)]
pub(super) fn airing(p: Painter, r: Rect, sid: u16, thumb: &str, title: &str, detail: &str, status: &str, focused: bool, measure: &dyn plx_machine::machine::Measure) {
    p.rrect(r, 12.0, 12.0, face(focused));
    let (ink, sub) = inks(focused);
    let slot = Rect::new(r.x + 14.0, r.y + 10.0, 112.0, r.h - 20.0);
    if !thumb.is_empty() {
        let (tex, iw, ih) = plx_ui::widgets::resolve_tex_wh_on(sid, thumb, 240, 240, 1);
        if tex != 0 && iw > 0.0 && ih > 0.0 {
            let w = (slot.h * (iw / ih).clamp(0.6, 16.0 / 9.0)).min(slot.w);
            let c = Rect::new(slot.x + (slot.w - w) * 0.5, slot.y, w, slot.h);
            p.tex_uv(tex, cover(c, iw, ih), c, 8.0, [1.0, 1.0, 1.0, 1.0]);
        }
    }
    let x = slot.x + slot.w + 24.0;
    let mut right = r.x + r.w - 28.0;
    if !status.is_empty() {
        let w = width(status, theme::size::CAPTION, measure);
        text(p, status, right - w, r.y + r.h * 0.5, theme::size::CAPTION, sub, 0, w + 2.0);
        dot(p, right - w - 30.0, r.y + r.h * 0.5, 18.0, if focused { theme::ACCENT_INK() } else { REC_RED });
        right -= w + 54.0;
    }
    text(p, title, x, r.y + 30.0, theme::size::LABEL, ink, 1, right - x);
    text(p, detail, x, r.y + 64.0, theme::size::CAPTION, sub, 0, right - x);
}

fn width(s: &str, sz: i32, measure: &dyn plx_machine::machine::Measure) -> f32 {
    std::ffi::CString::new(s).map_or(0.0, |c| measure.width(&c, sz, false))
}

/// The part of a picture that covers `r` without stretching it.
fn cover(r: Rect, iw: f32, ih: f32) -> [f32; 4] {
    let (ra, ia) = (r.w / r.h, iw / ih);
    if ia > ra {
        let u = (1.0 - ra / ia) * 0.5;
        [u, 0.0, 1.0 - u, 1.0]
    } else {
        let v = (1.0 - ia / ra) * 0.5;
        [0.0, v, 1.0, 1.0 - v]
    }
}

/// `s` in at most `most` lines; the last carries the rest, for its drawing to elide.
fn wrap(s: &str, sz: i32, max_w: f32, most: usize, measure: &dyn plx_machine::machine::Measure) -> Vec<String> {
    let fits = |t: &str| width(t, sz, measure) <= max_w;
    let mut out: Vec<String> = Vec::new();
    if most == 0 { return out; }
    for word in s.split_whitespace() {
        let full = out.len() == most;
        match out.last_mut() {
            Some(l) if full || fits(&format!("{l} {word}")) => { l.push(' '); l.push_str(word); }
            _ => out.push(word.to_owned()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::LiveRec;
    use super::*;

    fn opt(id: &str, value: &str, choices: &[(&str, &str)]) -> RecordOption {
        RecordOption { id: id.into(), value: value.into(), choices: choices.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect() }
    }

    fn form() -> RecordForm {
        let common = || vec![
            opt("minVideoQuality", "0", &[("0", "Prefer HD"), ("720", "HD only")]), opt(EARLY, "0", &[]), opt(LATE, "0", &[]),
            opt(CHANNEL, "", &[("", "Any"), ("c2", "Two")]), opt(TIMESLOT, "-1", &[("-1", "Any")]),
            opt("comskipMethod", "-1", &[("-1", "Use DVR Setting")]), opt(LIBRARY, "3", &[("3", "TV Shows"), ("4", "Kids TV")]),
        ];
        let mut series = common();
        series.push(opt(EPISODES, "0", &[("0", "New and Repeat Airings"), ("1", "New Airings Only")]));
        series.push(opt("autoDeletionItemPolicyUnwatchedLibrary", "0", &[("0", "All episodes"), ("5", "5 latest episodes")]));
        series.push(opt("autoDeletionItemPolicyWatchedLibrary", "0", &[("0", "Never")]));
        let airing = |begins, channel: &str| RecordAiring { begins, channel: channel.into(), ..Default::default() };
        RecordForm { show: "show".into(), episode: "ep".into(),
            choices: vec![RecordChoice { kind: RecKind::Episode, options: common() }, RecordChoice { kind: RecKind::Series, options: series }],
            airings: vec![airing(100, "c1"), airing(200, "c2")] }
    }

    fn ready() -> LiveTvModel { LiveTvModel { form: Some(form()), ..Default::default() } }

    fn ruled(kind: RecKind) -> LiveTvModel {
        let guid = if kind == RecKind::Series { "show" } else { "ep" };
        LiveTvModel { recs: vec![LiveRec { id: "7".into(), kind, guid: guid.into(), ..Default::default() }], ..ready() }
    }

    fn view() -> RecordView { RecordView::new(RecordSubject { show: "show".into(), episode: "ep".into(), title: "T".into(), ..Default::default() }) }

    fn press(v: &mut RecordView, m: &LiveTvModel, keys: &[Key]) -> (Outcome, Vec<LiveTvOut>) {
        let mut out = Vec::new();
        let mut last = Outcome::Stay;
        for k in keys { last = v.key(*k, m, &mut out); }
        (last, out)
    }

    fn recorded(kind: RecKind, settings: &[(&str, &str)]) -> LiveTvOut {
        LiveTvOut::SetRecord { kind, show: "show".into(), episode: "ep".into(), title: "T".into(),
            settings: settings.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }
    }

    #[test]
    fn ok_records_the_episode_and_right_then_ok_the_series() {
        assert_eq!(press(&mut view(), &ready(), &[Key::Ok]), (Outcome::Close, vec![recorded(RecKind::Episode, &[])]));
        assert_eq!(press(&mut view(), &ready(), &[Key::Right, Key::Ok]), (Outcome::Close, vec![recorded(RecKind::Series, &[])]));
    }

    #[test]
    fn it_records_before_the_server_has_answered_and_never_shows_another_programmes_form() {
        assert_eq!(press(&mut view(), &LiveTvModel::default(), &[Key::Down, Key::Ok]), (Outcome::Close, vec![recorded(RecKind::Episode, &[])]));
        let mut m = ready();
        m.form.as_mut().unwrap().episode = "other".into();
        assert_eq!(view().tiles(&m), 0);
    }

    #[test]
    fn a_tile_opens_its_values_and_the_choice_goes_with_the_recording() {
        let (mut v, m) = (view(), ready());
        assert_eq!(press(&mut v, &m, &[Key::Down, Key::Ok]), (Outcome::Stay, vec![]));
        assert_eq!(v.level, Level::Pick { from_card: true });
        // on time, 1, 2, 5
        press(&mut v, &m, &[Key::Down, Key::Down, Key::Down, Key::Ok]);
        assert_eq!((v.level, v.spot), (Level::Choose, Spot::Tile(0)), "back on the tile it came from");
        assert_eq!(v.offers(&m, RecKind::Episode)[0].shown(), "5 min early");
        assert_eq!(press(&mut v, &m, &[Key::Up, Key::Ok]).1, [recorded(RecKind::Episode, &[(EARLY, "5")])]);
    }

    #[test]
    fn a_choice_made_for_the_episode_is_not_the_series() {
        let (mut v, m) = (view(), ready());
        press(&mut v, &m, &[Key::Down, Key::Ok, Key::Down, Key::Ok, Key::Up]);
        assert_eq!(press(&mut v, &m, &[Key::Right, Key::Ok]).1, [recorded(RecKind::Series, &[])]);
    }

    #[test]
    fn the_last_tile_opens_every_option_and_back_comes_up_one_level_at_a_time() {
        let (mut v, m) = (view(), ready());
        press(&mut v, &m, &[Key::Right, Key::Down, Key::Right, Key::Right, Key::Right]);
        assert_eq!((v.spot, v.more(&m)), (Spot::Tile(3), 7));
        press(&mut v, &m, &[Key::Ok, Key::Down, Key::Ok]);
        assert_eq!((v.level, v.row), (Level::Pick { from_card: false }, 1));
        assert_eq!(v.back(), Outcome::Stay);
        assert_eq!((v.level, v.row), (Level::Options, 1));
        assert_eq!(v.back(), Outcome::Stay);
        assert_eq!((v.level, v.spot), (Level::Choose, Spot::Tile(3)));
        assert_eq!(v.back(), Outcome::Close);
    }

    #[test]
    fn the_options_page_records_the_series_from_its_own_button() {
        let (mut v, m) = (view(), ready());
        press(&mut v, &m, &[Key::Right, Key::Down, Key::Right, Key::Right, Key::Right, Key::Ok, Key::Ok, Key::Down, Key::Ok]);
        assert_eq!(press(&mut v, &m, &[Key::Right, Key::Ok]), (Outcome::Close, vec![recorded(RecKind::Series, &[(EPISODES, "1")])]));
    }

    #[test]
    fn a_recorded_series_can_be_changed_or_stopped() {
        let m = ruled(RecKind::Series);
        assert_eq!(view().cards(&m), [Act::Options, Act::Stop]);
        assert_eq!(press(&mut view(), &m, &[Key::Right, Key::Ok]), (Outcome::Close, vec![LiveTvOut::CancelRule { id: "7".into() }]));
        let mut v = view();
        let (_, out) = press(&mut v, &m, &[Key::Ok, Key::Ok, Key::Down, Key::Ok]);
        assert_eq!(out, [LiveTvOut::EditRule { id: "7".into(), setting: EPISODES.into(), value: "1".into() }]);
        assert!(v.offers(&m, RecKind::Series).iter().all(|o| o.id != LIBRARY), "a rule's library cannot be changed");
        assert_eq!(press(&mut v, &m, &[Key::Right, Key::Ok]).1, [], "nothing at the right to press: it is recorded already");
    }

    #[test]
    fn a_recorded_episode_can_become_the_series() {
        let m = ruled(RecKind::Episode);
        assert_eq!(view().cards(&m), [Act::Options, Act::Record(RecKind::Series), Act::Stop]);
        assert_eq!(press(&mut view(), &m, &[Key::Right, Key::Ok]).1, [recorded(RecKind::Series, &[])]);
    }

    #[test]
    fn choosing_the_value_it_has_sends_nothing() {
        assert_eq!(press(&mut view(), &ruled(RecKind::Series), &[Key::Ok, Key::Ok, Key::Ok]).1, []);
    }

    #[test]
    fn a_film_has_one_card_and_no_series_settings() {
        let v = RecordView::new(RecordSubject { show: "f".into(), episode: "f".into(), ..Default::default() });
        assert_eq!(v.cards(&LiveTvModel::default()), [Act::Record(RecKind::Film)]);
        let film = offers(RecKind::Film, &form().choices[1].options, false);
        assert_eq!(film.iter().map(|o| o.name).collect::<Vec<_>>(), ["Start early", "Finish late", "Picture", "Save to"]);
    }

    #[test]
    fn coming_up_follows_the_channel_chosen() {
        let (mut v, m) = (view(), ready());
        assert_eq!(v.airings(&m).len(), 2);
        v.edits.push((RecKind::Series, CHANNEL.into(), "c2".into()));
        assert_eq!(v.airings(&m).iter().map(|a| a.begins).collect::<Vec<_>>(), [200]);
    }

    #[test]
    fn new_only_on_a_show_with_nothing_marked_new_says_so() {
        let (mut v, mut m) = (view(), ready());
        assert_eq!(v.unmatched(&m), None);
        v.edits.push((RecKind::Series, EPISODES.into(), "1".into()));
        assert_eq!((v.airings(&m).len(), v.unmatched(&m)), (0, Some(NONE_NEW)));
        m.form.as_mut().unwrap().airings[1].new = true;
        assert_eq!((v.airings(&m).len(), v.unmatched(&m)), (1, None), "one is new, and only that one is listed");
        // lined up by the server: listed whatever the guide marks
        let f = m.form.as_mut().unwrap();
        (f.airings[1].new, f.airings[0].scheduled) = (false, true);
        assert_eq!((v.airings(&m)[0].begins, v.unmatched(&m)), (100, None));
        m.form.as_mut().unwrap().airings.clear();
        assert_eq!(v.unmatched(&m), None, "nothing in the guide at all is not the options' doing");
    }

    #[test]
    fn a_channel_that_does_not_show_it_says_so_and_a_recorded_series_is_told_too() {
        let (mut v, mut m) = (view(), ready());
        v.edits.push((RecKind::Series, CHANNEL.into(), "c9".into()));
        assert_eq!(v.unmatched(&m), Some(NONE_MATCH));
        m = ruled(RecKind::Series);
        let series = &mut m.form.as_mut().unwrap().choices[1].options;
        series.iter_mut().find(|o| o.id == EPISODES).unwrap().value = "1".into();
        assert_eq!(view().unmatched(&m), Some(NONE_NEW));
    }

    #[test]
    fn focus_stays_on_something_when_the_rule_goes() {
        let mut v = view();
        press(&mut v, &ruled(RecKind::Episode), &[Key::Right, Key::Right]);
        assert_eq!(v.spot, Spot::Card(2));
        v.settle(&ready());
        assert_eq!(v.spot, Spot::Card(1));
    }

    #[test]
    fn left_from_the_first_column_is_the_sidebars() {
        assert_eq!(press(&mut view(), &ready(), &[Key::Left]).0, Outcome::Pass);
        assert_eq!(press(&mut view(), &ready(), &[Key::Right, Key::Left]).0, Outcome::Stay);
    }

    #[test]
    fn everything_the_page_offers_stays_on_the_screen() {
        let (mut v, m) = (view(), ready());
        for keys in [&[][..], &[Key::Right, Key::Down, Key::Right, Key::Right, Key::Right][..], &[Key::Ok][..], &[Key::Ok][..]] {
            press(&mut v, &m, keys);
            let stops = v.stops(&m);
            for (i, (_, r)) in stops.iter().enumerate() {
                assert!(r.x >= LEFT && r.x + r.w <= RIGHT + 0.5 && r.y + r.h <= plx_ui::consts::SCR_H - 40.0, "{r:?}");
                assert!(stops[..i].iter().all(|(_, o)| o.x + o.w <= r.x || r.x + r.w <= o.x || o.y + o.h <= r.y || r.y + r.h <= o.y), "overlaps: {r:?}");
            }
        }
    }

    #[test]
    fn days_read_as_people_say_them() {
        let _g = plx_platform::i18n::language_on_this_thread_for_test(plx_platform::i18n::Preference::En);
        let today = [2026, 12, 29]; // a Tuesday
        assert_eq!(day_word(today, 20, today), "Tonight");
        assert_eq!(day_word(today, 9, today), "Today");
        assert_eq!(day_word([2026, 12, 30], 20, today), "Tomorrow");
        assert_eq!(day_word([2026, 12, 31], 20, today), "Thursday");
        assert_eq!(day_word([2027, 1, 3], 20, today), "Sunday");
        assert!(day_word([2027, 1, 8], 20, today).contains('8'));
    }
}
