//! Amber: the Music page (`docs/music-design.md`).
//!
//! One page with its own small history: Recommended (the library's shelves), Artists, Albums and Tracks
//! under a row of tabs, and from them an artist's page, an album's page, Now Playing and the queue. The
//! page owns no data: the application hands it a snapshot ([`MusicModel`], `MusicScreen::input`) and the
//! page asks for what it needs with [`MusicOut`].

use crate::registry::{AppFx, ContentLike};
use plx_machine::machine::{
    Canon, Cx, Edge, Effects, EntryId, FocusKey, Fx, GroupId, Handled, InputKind, Key, LogicalState, Machine,
};
use plx_machine::present::Provenance;
use plx_plex::plex::music::{Lyrics, MusicHub, MusicItem, MusicKind};
use plx_ui::screen::{
    At, AxisMask, Dir, DrawFrame, EdgeRule, ElemKind, FocusSource, Focusable, GroupKind, GroupSpec, HitSource,
    Placed, RenderStrategy, Screen, ScreenEvent, Seat, Step,
};
use plx_ui::page_header::{HeaderItem, HeaderSwap, PageHeader, PageHeaderSpec};
use plx_ui::widgets::{CtlPop, TabStrip};
use plx_ui::{theme, Painter, Rect};
use std::collections::HashMap;
use std::ffi::CString;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MusicStatus {
    #[default]
    Loading,
    Ready,
    /// The server has no music library.
    None,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// One list the page reads: a section listing, an artist's albums, an album's tracks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicList {
    pub items: Vec<MusicItem>,
    pub total: usize,
    pub loading: bool,
    pub loaded: bool,
    pub failed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NowPlaying {
    pub item: MusicItem,
    pub pos_ms: i64,
    pub duration_ms: i64,
    pub playing: bool,
    pub buffering: bool,
    /// What the viewer is waiting for, while a track is on its way (empty once it plays).
    pub status: String,
    /// How far that is, 0..1, or negative when not known.
    pub progress: f32,
    /// Moves a few times a second while waiting, for the moving mark.
    pub anim: u32,
    /// The words of the track, once the server has answered and has some.
    pub lyrics: Option<std::sync::Arc<Lyrics>>,
}

/// A Sonos speaker the music can be sent to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speaker {
    pub id: String,
    pub name: String,
    /// 0..100, or -1 while not known.
    pub volume: i32,
    /// The music plays on this one (it is in the playing group).
    pub current: bool,
    /// Its group is being changed.
    pub busy: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicModel {
    pub status: MusicStatus,
    /// The server the art paths belong to (raw id).
    pub sid: u16,
    pub section_title: String,
    pub hubs: Vec<MusicHub>,
    pub lists: HashMap<String, MusicList>,
    pub now: Option<NowPlaying>,
    /// The queue in play order and the position the viewer hears.
    pub queue: Vec<MusicItem>,
    pub qpos: usize,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// Where the music plays: a speaker's name, empty for this TV.
    pub output: String,
    pub speakers: Vec<Speaker>,
    pub scanning: bool,
    /// The playing group's volume when it holds more than one speaker (-1 otherwise).
    pub group_volume: i32,
    /// Tracks the server has been asked about: whether it holds their words.
    pub lyric_known: HashMap<String, bool>,
    pub note: String,
    /// The viewer pressed blue on another page: open on Now Playing.
    pub open_now_playing: bool,
    /// Another page asked for this album (a card on Home).
    pub open_album: Option<MusicItem>,
    /// Search asked for this artist, album or song: the page opens on it and holds nothing behind it, so BACK
    /// returns to the results. A song plays, in its album.
    pub open: Option<MusicItem>,
}

/// What the page asks of the application.
#[derive(Clone, Debug, PartialEq)]
pub enum MusicOut {
    /// Make sure list `key` is loaded (`hubs`, `artists`, `albums`, `tracks`, `artist:<rk>`, `album:<rk>`, ...).
    Load { key: String },
    More { key: String },
    /// Play these tracks from `start`.
    Play { items: Vec<MusicItem>, start: usize, shuffle: bool },
    PlayNext { item: MusicItem },
    AddToQueue { item: MusicItem },
    TogglePause,
    Next,
    Previous,
    Seek { ms: i64 },
    Stop,
    ToggleShuffle,
    CycleRepeat,
    JumpTo { pos: usize },
    /// Start a radio from a track: the tracks sonically near it follow. Needs Plex Pass and sonic analysis.
    Radio { rk: String },
    /// Rate an item, half stars 0..10 (0 clears it). WRITES to the server.
    Rate { rk: String, half_stars: i32 },
    /// Black out the whole screen, the sidebar and clock too.
    ScreenOff,
    /// Look for speakers on the network.
    Speakers,
    /// Play on this speaker (empty: on this TV).
    UseSpeaker { id: String },
    /// Tick or clear a speaker's box: the first starts the music there, later ones join or leave its group.
    ToggleSpeaker { id: String },
    GroupVolume { delta: i32 },
    SpeakerVolume { id: String, delta: i32 },
}

#[derive(Clone, Debug, PartialEq)]
enum View {
    Home,
    Artists,
    Albums,
    Tracks,
    Playlists,
    Settings,
    Artist(MusicItem),
    Album(MusicItem),
    NowPlaying,
    Queue,
    Speakers,
}

/// A row of the speaker list.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SRow {
    Tv,
    Room(usize),
    Group,
}

const TABS: [&str; 6] = ["Recommended", "Artists", "Albums", "Tracks", "Playlists", "Settings"];
const ELEM: u32 = 1;
const GROUP: GroupId = GroupId(0);
const LEFT: f32 = plx_ui::consts::MARGIN_X;
const RIGHT: f32 = plx_ui::consts::SCR_W - plx_ui::consts::MARGIN_X - plx_ui::widgets::PAGE_SHIFT_CLOSED;
const SCR_H: f32 = plx_ui::consts::SCR_H;
const TOP: f32 = 150.0;
/// Where the first row of a page under the tab row stands: the library pages' grid top.
const GRID_TOP: f32 = plx_ui::page_header::GRID_TOP;
const COLS: usize = 6;
const GRID_GAP: f32 = 26.0;
/// A grid card and its caption.
const CARD_PITCH_Y: f32 = 344.0;
/// The height of a card below its cover: the gap and the two caption lines.
const CARD_CAPTION: f32 = 78.0;
/// The portrait, name and buttons at the head of an artist's page.
const ARTIST_HEADER: f32 = 250.0;

fn card_w() -> f32 {
    ((RIGHT - LEFT - GRID_GAP * (COLS as f32 - 1.0)) / COLS as f32).floor()
}

pub struct MusicScreen {
    entry: EntryId,
    model: MusicModel,
    seen: bool,
    view: View,
    stack: Vec<(View, usize, usize)>,
    /// The cursor in the current list or grid (flat index) and the first row shown.
    cur: usize,
    /// Which of Play / Shuffle the cursor last stood on (Up from the list goes back to it).
    btn: usize,
    first: usize,
    /// The grid pages (Artists, Albums, Playlists, an artist's albums) scroll in pixels, on a spring, as the library
    /// pages do: where the page is drawn, and where the focused row wants it.
    scroll: plx_ui::Spring,
    scroll_to: f32,
    /// The tab row's motion, on the same widgets the library pages' header row wears: its capsules travel and the
    /// focused tab pops.
    hcaps: TabStrip,
    hpop: CtlPop<1>,
    /// Home: shelf and card.
    hub_row: usize,
    hub_col: usize,
    hub_first: usize,
    tabs: bool,
    /// Now Playing: which row (0 progress, 1 transport, 2 rating) and control.
    np_row: usize,
    np_col: usize,
    /// The rating being set, in half stars.
    stars: i32,
    asked: Vec<String>,
    want_play: Option<(String, bool)>,
    /// The song the page was opened on, played when its album's tracks arrive.
    want_track: Option<String>,
    /// The viewer opened a list from here; the first time its data arrives the cursor is reset.
    fresh: bool,
    /// Speakers: Left / Right change the volume of the row under the cursor (Right starts it; OK or Back ends it).
    adjust: bool,
    /// Now Playing shows the words of the track where the cover would be (the green key).
    lyrics_on: bool,
}

impl MusicScreen {
    pub const WORD: &'static str = "music";
    pub const SHAPE: &'static str = "MusicScreen{entry:u32,view:u32,cur:u32,tabs:u32}";

    pub fn new(entry: EntryId) -> Self {
        Self {
            entry,
            model: MusicModel::default(),
            seen: false,
            view: View::Home,
            stack: Vec::new(),
            cur: 0,
            btn: 0,
            first: 0,
            scroll: plx_ui::Spring::at(0.0),
            scroll_to: 0.0,
            hcaps: TabStrip::new(),
            hpop: CtlPop::new(),
            hub_row: 0,
            hub_col: 0,
            hub_first: 0,
            tabs: false,
            np_row: 1,
            np_col: 2,
            stars: 0,
            asked: Vec::new(),
            want_play: None,
            want_track: None,
            fresh: true,
            adjust: false,
            lyrics_on: false,
        }
    }

    /// Is BACK about to leave the page, not step back inside it?
    pub fn at_its_first_view(&self) -> bool {
        self.stack.is_empty() && !self.tabs && !self.adjust
    }

    pub fn wants_model(&self) -> bool {
        !self.seen
    }

    /// The application's snapshot. `true` when what the page shows changed.
    pub fn input(&mut self, model: MusicModel) -> bool {
        self.seen = true;
        if model == self.model {
            return false;
        }
        let open = model.open_now_playing && model.now.is_some() && self.view != View::NowPlaying;
        let album = model.open_album.clone();
        let found = model.open.clone();
        // Amber: another server or library (or one that has just come back): its lists are asked for afresh
        if model.sid != self.model.sid || model.section_title != self.model.section_title || model.status != self.model.status {
            self.asked.clear();
        }
        self.model = model;
        if open {
            self.stack.clear();
            self.view = View::Home;
            self.push(View::NowPlaying);
        } else if let Some(item) = found {
            self.stack.clear();
            self.cur = 0;
            self.first = 0;
            self.tabs = false;
            self.fresh = true;
            self.rest_scroll();
            self.want_track = (item.kind == MusicKind::Track).then(|| item.rk.clone());
            self.view = match item.kind {
                MusicKind::Artist => View::Artist(item),
                MusicKind::Track => View::Album(MusicItem { kind: MusicKind::Album, rk: item.parent_rk.clone(), title: item.parent_title.clone(),
                    parent_title: item.grandparent_title.clone(), thumb: item.cover().to_owned(), ..Default::default() }),
                _ => View::Album(item),
            };
        } else if let Some(a) = album {
            self.stack.clear();
            self.view = View::Home;
            self.push(View::Album(a));
        } else if self.view == View::NowPlaying && self.model.now.is_none() {
            // nothing plays any more (it ended, or never started): back to where the viewer came from, with the music to pick from
            if !self.pop() {
                self.view = View::Home;
            }
        }
        let n = self.len();
        self.cur = self.cur.min(n.saturating_sub(1));
        self.follow();
        true
    }

    // ---- what the current view shows -------------------------------------------------------------

    fn key(&self) -> Option<String> {
        match &self.view {
            View::Home => Some("hubs".into()),
            View::Artists => Some("artists".into()),
            View::Albums => Some("albums".into()),
            View::Tracks => Some("tracks".into()),
            View::Playlists => Some("playlists".into()),
            View::Artist(a) => Some(format!("artist:{}", a.rk)),
            View::Album(a) if a.kind == MusicKind::Playlist => Some(format!("playlist:{}", a.rk)),
            View::Album(a) => Some(format!("album:{}", a.rk)),
            View::NowPlaying | View::Queue | View::Settings | View::Speakers => None,
        }
    }

    fn list(&self) -> &[MusicItem] {
        match self.key().and_then(|k| self.model.lists.get(&k)) {
            Some(l) => &l.items,
            None => &[],
        }
    }

    /// Items the cursor walks: grids and lists. Artist and album pages put two buttons first.
    fn len(&self) -> usize {
        match &self.view {
            View::Home => 0,
            View::Artist(_) | View::Album(_) => 2 + self.list().len(),
            View::NowPlaying => 0,
            View::Settings => 2,
            View::Queue => self.model.queue.len(),
            View::Speakers => self.speaker_rows().len(),
            _ => self.list().len(),
        }
    }

    fn top_level(&self) -> bool {
        matches!(self.view, View::Home | View::Artists | View::Albums | View::Tracks | View::Playlists | View::Settings)
    }

    fn tab_index(&self) -> usize {
        match self.view {
            View::Artists => 1,
            View::Albums => 2,
            View::Tracks => 3,
            View::Playlists => 4,
            View::Settings => 5,
            _ => 0,
        }
    }

    fn goto_tab(&mut self, t: usize) {
        self.view = [View::Home, View::Artists, View::Albums, View::Tracks, View::Playlists, View::Settings][t.min(5)].clone();
        self.cur = 0;
        self.first = 0;
        self.fresh = true;
        self.rest_scroll();
    }

    fn push(&mut self, v: View) {
        let old = std::mem::replace(&mut self.view, v);
        self.stack.push((old, self.cur, self.first));
        self.cur = 0;
        self.first = 0;
        self.tabs = false;
        self.adjust = false;
        self.fresh = true;
        self.rest_scroll();
    }

    fn pop(&mut self) -> bool {
        match self.stack.pop() {
            Some((v, cur, first)) => {
                self.view = v;
                self.cur = cur;
                self.first = first;
                self.adjust = false;
                self.rest_scroll();
                true
            }
            None => false,
        }
    }

    /// The list the current view needs and has not asked for yet (asked once, then remembered).
    pub fn next_load(&mut self) -> Option<String> {
        let key = self.key()?;
        if self.model.status != MusicStatus::Ready || self.model.lists.contains_key(&key) && key != "hubs" {
            return None;
        }
        if key == "hubs" && !self.model.hubs.is_empty() {
            return None;
        }
        if self.asked.contains(&key) {
            return None;
        }
        self.asked.push(key.clone());
        Some(key)
    }

    /// Ask for the data the current view needs, once.
    fn want<H: ContentLike>(&mut self, fx: &mut Effects<'_, H>) {
        if let Some(key) = self.next_load() {
            fx.push(Fx::App(AppFx::Music(MusicOut::Load { key })));
        }
    }

    fn out<H: ContentLike>(fx: &mut Effects<'_, H>, o: MusicOut) {
        fx.push(Fx::App(AppFx::Music(o)));
    }

    // ---- keys -----------------------------------------------------------------------------------

    /// Where the page scrolls to (in pixels) so the focused row of a grid shows whole, moving as little as it can from
    /// `from`. The first row is the page's top (on an artist's page, the header with it).
    fn scroll_goal(&self, from: f32) -> f32 {
        let (head, row) = match &self.view {
            View::Artists | View::Albums | View::Playlists => (0.0, self.cur / COLS),
            View::Artist(_) if self.cur >= 2 => (ARTIST_HEADER, (self.cur - 2) / COLS),
            _ => return 0.0,
        };
        if row == 0 {
            return 0.0;
        }
        let top = head + row as f32 * CARD_PITCH_Y;
        let y0 = self.top();
        let bottom = SCR_H - if self.model.now.is_some() { 124.0 } else { 24.0 };
        let lo = top + y0 + card_w() + CARD_CAPTION - bottom;
        from.clamp(lo.min(top), top)
    }

    /// The cursor moved: the page scrolls to it.
    fn follow(&mut self) {
        self.scroll_to = self.scroll_goal(self.scroll_to);
    }

    /// A page opened (or came back): it rests where the cursor wants it, with no glide.
    fn rest_scroll(&mut self) {
        self.scroll_to = self.scroll_goal(0.0);
        self.scroll = plx_ui::Spring::at(self.scroll_to);
    }

    /// The line a page's first row stands at: under the tab row on the top-level pages, at the page top elsewhere.
    fn top(&self) -> f32 {
        if self.top_level() { GRID_TOP } else { TOP }
    }

    fn rows_from(top: f32, row_h: f32) -> usize {
        (((SCR_H - top - 40.0) / row_h).floor() as usize).max(1)
    }

    fn grid_visible_rows() -> usize {
        (((SCR_H - TOP) / CARD_PITCH_Y).floor() as usize).max(1)
    }

    fn list_visible_rows(row_h: f32) -> usize {
        (((SCR_H - TOP - 40.0) / row_h).floor() as usize).max(1)
    }

    fn keep_in_view(&mut self, per_row: usize, visible: usize) {
        let row = self.cur / per_row.max(1);
        if row < self.first {
            self.first = row;
        } else if row >= self.first + visible {
            self.first = row + 1 - visible;
        }
    }

    fn key_press<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        if self.model.status != MusicStatus::Ready {
            return Handled::No;
        }
        if self.tabs {
            return self.tab_key(key, fx);
        }
        let h = match self.view.clone() {
            View::Home => self.home_key(key, fx),
            View::Artists | View::Albums | View::Playlists => self.grid_key(key, fx),
            View::Tracks => self.track_list_key(key, fx),
            View::Artist(a) => self.artist_key(key, &a, fx),
            View::Album(a) => self.album_key(key, &a, fx),
            View::NowPlaying => self.np_key(key, fx),
            View::Queue => self.queue_key(key, fx),
            View::Speakers => self.speakers_key(key, fx),
            View::Settings => self.settings_key(key),
        };
        fx.invalidate(Provenance::Input);
        h
    }

    fn tab_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        let t = self.tab_index();
        match key {
            Key::Left if t > 0 => self.goto_tab(t - 1),
            Key::Left => return Handled::No,
            Key::Right if t + 1 < TABS.len() => self.goto_tab(t + 1),
            Key::Down | Key::Ok => self.tabs = false,
            Key::Up => {}
            _ => return Handled::No,
        }
        self.want(fx);
        fx.invalidate(Provenance::Input);
        Handled::Yes
    }

    fn home_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        let hubs = &self.model.hubs;
        if hubs.is_empty() {
            if key == Key::Up {
                self.tabs = true;
                return Handled::Yes;
            }
            return Handled::No;
        }
        match key {
            Key::Up if self.hub_row == 0 => {
                self.tabs = true;
            }
            Key::Up => {
                self.hub_row -= 1;
                self.hub_col = self.hub_col.min(hubs[self.hub_row].items.len().saturating_sub(1));
            }
            Key::Down if self.hub_row + 1 < hubs.len() => {
                self.hub_row += 1;
                self.hub_col = self.hub_col.min(hubs[self.hub_row].items.len().saturating_sub(1));
            }
            Key::Down => {}
            Key::Left if self.hub_col == 0 => return Handled::No,
            Key::Left => self.hub_col -= 1,
            Key::Right => {
                if self.hub_col + 1 < hubs[self.hub_row].items.len() {
                    self.hub_col += 1;
                }
            }
            Key::Ok => {
                if let Some(item) = hubs[self.hub_row].items.get(self.hub_col).cloned() {
                    self.open_item(item, fx);
                }
            }
            _ => return Handled::No,
        }
        let visible = 2;
        if self.hub_row < self.hub_first {
            self.hub_first = self.hub_row;
        } else if self.hub_row >= self.hub_first + visible {
            self.hub_first = self.hub_row + 1 - visible;
        }
        Handled::Yes
    }

    /// OK on a card or row: an artist and an album open their pages, a track plays.
    fn open_item<H: ContentLike>(&mut self, item: MusicItem, fx: &mut Effects<'_, H>) {
        match item.kind {
            MusicKind::Artist => {
                self.push(View::Artist(item));
                self.want(fx);
            }
            MusicKind::Album | MusicKind::Playlist => {
                self.push(View::Album(item));
                self.want(fx);
            }
            MusicKind::Track => {
                Self::out(fx, MusicOut::Play { items: vec![item], start: 0, shuffle: false });
                self.push(View::NowPlaying);
            }
            _ => {}
        }
    }

    fn grid_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        let n = self.list().len();
        if n == 0 {
            return if key == Key::Up { self.tabs = true; Handled::Yes } else { Handled::No };
        }
        let col = self.cur % COLS;
        match key {
            Key::Left if col == 0 => return Handled::No,
            Key::Left => self.cur -= 1,
            Key::Right if self.cur + 1 < n && col + 1 < COLS => self.cur += 1,
            Key::Right => {}
            Key::Up if self.cur < COLS => self.tabs = true,
            Key::Up => self.cur -= COLS,
            Key::Down if self.cur + COLS < n => self.cur += COLS,
            Key::Down => {
                // the last row: the last card
                if self.cur / COLS < (n - 1) / COLS {
                    self.cur = n - 1;
                }
            }
            Key::Ok => {
                if let Some(item) = self.list().get(self.cur).cloned() {
                    self.open_item(item, fx);
                    return Handled::Yes;
                }
            }
            _ => return Handled::No,
        }
        self.follow();
        // near the end of what has loaded: more
        if let Some(k) = self.key() {
            if self.cur + COLS * 2 >= n && self.model.lists.get(&k).is_some_and(|l| l.items.len() < l.total && !l.loading) {
                Self::out(fx, MusicOut::More { key: k });
            }
        }
        Handled::Yes
    }

    fn track_list_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        let n = self.list().len();
        if n == 0 {
            return if key == Key::Up { self.tabs = true; Handled::Yes } else { Handled::No };
        }
        match key {
            Key::Up if self.cur == 0 => self.tabs = true,
            Key::Up => self.cur -= 1,
            Key::Down if self.cur + 1 < n => self.cur += 1,
            Key::Down | Key::Right => {}
            Key::Left => return Handled::No,
            Key::Ok => {
                let items = self.list().to_vec();
                Self::out(fx, MusicOut::Play { items, start: self.cur, shuffle: false });
                self.push(View::NowPlaying);
                return Handled::Yes;
            }
            _ => return Handled::No,
        }
        self.keep_in_view(1, Self::rows_from(GRID_TOP, 64.0));
        if let Some(k) = self.key() {
            if self.cur + 20 >= n && self.model.lists.get(&k).is_some_and(|l| l.items.len() < l.total && !l.loading) {
                Self::out(fx, MusicOut::More { key: k });
            }
        }
        Handled::Yes
    }

    fn artist_key<H: ContentLike>(&mut self, key: Key, artist: &MusicItem, fx: &mut Effects<'_, H>) -> Handled {
        let albums = self.list().len();
        if self.cur < 2 {
            // Play and Shuffle, above the grid of albums
            match key {
                Key::Right => self.cur = 1,
                Key::Left if self.cur == 1 => self.cur = 0,
                Key::Left => return Handled::No,
                Key::Up => {}
                Key::Down if albums > 0 => {
                    self.btn = self.cur;
                    self.cur = 2 + self.btn.min(albums - 1);
                    self.follow();
                }
                Key::Down => {}
                Key::Ok => {
                    // play all of the artist's tracks: ask for them, and play when they arrive
                    let k = format!("tracks-of:{}", artist.rk);
                    self.want_play = Some((k.clone(), self.cur == 1));
                    if !self.model.lists.contains_key(&k) {
                        Self::out(fx, MusicOut::Load { key: k });
                    }
                }
                _ => return Handled::No,
            }
            return Handled::Yes;
        }
        let a = self.cur - 2;
        let col = a % COLS;
        match key {
            Key::Left if col == 0 => return Handled::No,
            Key::Left => self.cur -= 1,
            Key::Right if a + 1 < albums && col + 1 < COLS => self.cur += 1,
            Key::Right => {}
            Key::Up if a < COLS => self.cur = if a == 0 { 0 } else { 1 },
            Key::Up => self.cur -= COLS,
            Key::Down if a + COLS < albums => self.cur += COLS,
            Key::Down => {
                // the last row: the last album
                if a / COLS < (albums - 1) / COLS {
                    self.cur = 2 + albums - 1;
                }
            }
            Key::Ok => {
                if let Some(album) = self.list().get(a).cloned() {
                    self.push(View::Album(album));
                    self.want(fx);
                }
                return Handled::Yes;
            }
            _ => return Handled::No,
        }
        self.follow();
        Handled::Yes
    }

    fn album_key<H: ContentLike>(&mut self, key: Key, album: &MusicItem, fx: &mut Effects<'_, H>) -> Handled {
        if self.buttons_key(key) {
            return Handled::Yes;
        }
        let n = self.len();
        match key {
            Key::Up if self.cur == 0 => return Handled::Yes,
            Key::Up => self.cur -= 1,
            Key::Down if self.cur + 1 < n => self.cur += 1,
            Key::Down | Key::Right => {}
            Key::Left if self.cur == 1 => self.cur = 0,
            Key::Left => return Handled::No,
            Key::Ok => {
                let items = self.list().to_vec();
                match self.cur {
                    0 => Self::out(fx, MusicOut::Play { items, start: 0, shuffle: false }),
                    1 => Self::out(fx, MusicOut::Play { items, start: 0, shuffle: true }),
                    i => Self::out(fx, MusicOut::Play { items, start: i - 2, shuffle: false }),
                }
                let _ = album;
                self.push(View::NowPlaying);
                return Handled::Yes;
            }
            _ => return Handled::No,
        }
        self.keep_in_view(1, Self::list_visible_rows(64.0).saturating_sub(7).max(3));
        Handled::Yes
    }

    fn settings_key(&mut self, key: Key) -> Handled {
        match key {
            Key::Up if self.cur == 0 => self.tabs = true,
            Key::Up => self.cur -= 1,
            Key::Down if self.cur + 1 < 2 => self.cur += 1,
            Key::Down => {}
            Key::Left if self.cur == 0 && false => {}
            Key::Left => return Handled::No,
            Key::Right | Key::Ok => {
                if self.cur == 0 {
                    plx_data::layout::step_music_crossfade();
                } else {
                    plx_data::layout::toggle_music_levelling();
                }
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn draw_settings(&self, p: Painter, active: bool) {
        let xf = plx_data::layout::music_crossfade();
        let rows = [
            ("Crossfade", if xf == 0 { "Off (gapless)".to_string() } else { format!("{xf} seconds") }, "Tracks overlap by this long. Off plays them back to back with no gap."),
            ("Loudness levelling", if plx_data::layout::music_levelling() { "On".to_string() } else { "Off".to_string() }, "Quietens loud tracks to match the library, using the server's loudness analysis."),
        ];
        for (i, (name, value, help)) in rows.iter().enumerate() {
            let y = GRID_TOP + i as f32 * 130.0;
            let f = active && !self.tabs && self.cur == i;
            if f {
                p.rrect(Rect::new(LEFT - 12.0, y - 10.0, RIGHT - LEFT + 24.0, 110.0), 12.0, 12.0, theme::ACCENT());
            }
            let (ink, sub) = if f { (theme::ACCENT_INK(), theme::ACCENT_INK()) } else { (theme::TEXT_PRIMARY(), theme::TEXT_SECONDARY()) };
            Self::text(p, name, LEFT + 12.0, y + 26.0, theme::size::BODY, ink, 1, 800.0);
            Self::text(p, help, LEFT + 12.0, y + 66.0, theme::size::MICRO, sub, 0, 1100.0);
            Self::text(p, &format!("{value} \u{203a}"), RIGHT - 460.0, y + 26.0, theme::size::BODY, if f { theme::ACCENT_INK() } else { theme::RAIL_CURRENT() }, 1, 440.0);
        }
        Self::text(p, "Music is decoded on the TV, so surround mixes play as stereo and hi-res files play at 48 kHz.", LEFT, GRID_TOP + 300.0, theme::size::MICRO, theme::TEXT_TERTIARY(), 0, 1300.0);
    }

    /// This TV, each speaker (with its box), and, when two or more play together, the group's volume.
    fn speaker_rows(&self) -> Vec<SRow> {
        let mut v = vec![SRow::Tv];
        v.extend((0..self.model.speakers.len()).map(SRow::Room));
        if self.model.speakers.iter().filter(|s| s.current).count() >= 2 {
            v.push(SRow::Group);
        }
        v
    }

    fn speakers_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        let rows = self.speaker_rows();
        let n = rows.len();
        let volume_row = matches!(rows.get(self.cur), Some(SRow::Room(_) | SRow::Group));
        match key {
            Key::Up if self.cur > 0 => {
                self.cur -= 1;
                self.adjust = false;
            }
            Key::Down if self.cur + 1 < n => {
                self.cur += 1;
                self.adjust = false;
            }
            Key::Up | Key::Down => {}
            // as in the other lists Left goes to the sidebar; while a volume is being changed it steps it down
            Key::Left if !self.adjust => return Handled::No,
            Key::Right if !self.adjust && !volume_row => return Handled::No,
            Key::Right if !self.adjust => self.adjust = true,
            Key::Left | Key::Right => {
                let delta = if key == Key::Left { -4 } else { 4 };
                match rows.get(self.cur) {
                    Some(SRow::Room(i)) => {
                        if let Some(s) = self.model.speakers.get(*i) {
                            Self::out(fx, MusicOut::SpeakerVolume { id: s.id.clone(), delta });
                        }
                    }
                    Some(SRow::Group) => Self::out(fx, MusicOut::GroupVolume { delta }),
                    _ => return Handled::No,
                }
            }
            Key::Ok if self.adjust => self.adjust = false,
            Key::Ok => match rows.get(self.cur) {
                Some(SRow::Tv) => {
                    Self::out(fx, MusicOut::UseSpeaker { id: String::new() });
                    self.pop();
                    return Handled::Yes;
                }
                Some(SRow::Room(i)) => {
                    if let Some(s) = self.model.speakers.get(*i).filter(|s| !s.busy) {
                        Self::out(fx, MusicOut::ToggleSpeaker { id: s.id.clone() });
                    }
                }
                _ => {}
            },
            _ => return Handled::No,
        }
        self.keep_in_view(1, Self::rows_from(GRID_TOP, 64.0) - 1);
        Handled::Yes
    }

    fn queue_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        let n = self.model.queue.len();
        match key {
            Key::Up if self.cur > 0 => self.cur -= 1,
            Key::Down if self.cur + 1 < n => self.cur += 1,
            Key::Up | Key::Down => {}
            Key::Ok => {
                Self::out(fx, MusicOut::JumpTo { pos: self.cur });
                self.pop();
                return Handled::Yes;
            }
            _ => return Handled::No,
        }
        self.keep_in_view(1, Self::rows_from(GRID_TOP, 64.0) - 1);
        Handled::Yes
    }

    fn np_key<H: ContentLike>(&mut self, key: Key, fx: &mut Effects<'_, H>) -> Handled {
        let Some(now) = self.model.now.clone() else { return Handled::No };
        match key {
            Key::Up if self.np_row > 0 => {
                self.np_row -= 1;
                if self.np_row == 3 {
                    self.stars = now.item.user_rating.max(0.0) as i32;
                }
            }
            Key::Down if self.np_row < 3 => {
                self.np_row += 1;
                if self.np_row == 3 {
                    self.stars = now.item.user_rating.max(0.0) as i32;
                }
            }
            Key::Up => {}
            Key::Down => {}
            Key::Left | Key::Right => {
                let dir = if key == Key::Left { -1 } else { 1 };
                match self.np_row {
                    0 => Self::out(fx, MusicOut::Seek { ms: (now.pos_ms + dir * 10_000).clamp(0, now.duration_ms.max(0)) }),
                    1 => {
                        let c = self.np_col as i32 + dir as i32;
                        if (0..5).contains(&c) {
                            self.np_col = c as usize;
                        } else if c < 0 {
                            return Handled::No;
                        }
                    }
                    3 => {
                        let s = (self.stars + dir as i32).clamp(0, 10);
                        self.stars = s;
                    }
                    _ => {
                        let c = self.np_col.min(5) as i32 + dir as i32;
                        if c < 0 {
                            return Handled::No;
                        }
                        self.np_col = (c as usize).min(5);
                    }
                }
            }
            Key::Ok => match self.np_row {
                0 => Self::out(fx, MusicOut::TogglePause),
                1 => match self.np_col {
                    0 => Self::out(fx, MusicOut::ToggleShuffle),
                    1 => Self::out(fx, MusicOut::Previous),
                    2 => Self::out(fx, MusicOut::TogglePause),
                    3 => Self::out(fx, MusicOut::Next),
                    _ => Self::out(fx, MusicOut::CycleRepeat),
                },
                3 => Self::out(fx, MusicOut::Rate { rk: now.item.rk.clone(), half_stars: self.stars }),
                _ => match self.np_col {
                    0 => {
                        self.push(View::Queue);
                        self.cur = self.model.qpos;
                    }
                    1 => {
                        Self::out(fx, MusicOut::Radio { rk: now.item.rk.clone() });
                    }
                    2 => {
                        // the words in place of the cover, and the cover again (nothing when the song has none)
                        if now.lyrics.is_some() {
                            self.lyrics_on = !self.lyrics_on;
                        }
                    }
                    3 => {
                        self.push(View::Speakers);
                        self.cur = self.model.speakers.iter().position(|s| s.current).map_or(0, |i| i + 1);
                        Self::out(fx, MusicOut::Speakers);
                    }
                    4 => Self::out(fx, MusicOut::ScreenOff),
                    _ => {
                        Self::out(fx, MusicOut::Stop);
                        self.pop();
                    }
                },
            },
            _ => return Handled::No,
        }
        Handled::Yes
    }

    /// Playback keys, wherever the page is.
    fn media_key<H: ContentLike>(&mut self, wcode: u32, fx: &mut Effects<'_, H>) -> bool {
        use plx_ui::consts::*;
        let playing = self.model.now.is_some();
        match wcode {
            w if w == WCODE_PLAYPAUSE || w == WCODE_PLAY || w == WCODE_PAUSE || w == WCODE_PAUSE_ALT => {
                if playing {
                    Self::out(fx, MusicOut::TogglePause);
                    return true;
                }
            }
            w if w == WCODE_STOP || w == WCODE_STOP_KEY || w == WCODE_STOP_CD => {
                if playing {
                    Self::out(fx, MusicOut::Stop);
                    return true;
                }
            }
            w if w == WCODE_FASTFORWARD || w == WCODE_CH_UP_KEY => {
                if playing {
                    Self::out(fx, MusicOut::Next);
                    return true;
                }
            }
            w if w == WCODE_REWIND || w == WCODE_CH_DOWN_KEY => {
                if playing {
                    Self::out(fx, MusicOut::Previous);
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    // ---- drawing --------------------------------------------------------------------------------

    fn text(p: Painter, s: &str, x: f32, cy: f32, sz: i32, ink: [f32; 4], bold: i32, max_w: f32) {
        let shown = plx_gfx::text::elide(s, max_w.max(10.0), sz, bold, false);
        let Ok(c) = CString::new(shown) else { return };
        let y = plx_gfx::text::text_vcenter_y(sz, bold, cy);
        p.text(c.as_ptr(), x, y, sz, ink, 0, bold);
    }

    /// `s` centred in `r`, measured (not by guessing at the glyphs' width).
    fn centred(p: Painter, s: &str, r: Rect, sz: i32, ink: [f32; 4], bold: i32) {
        let Ok(c) = CString::new(s) else { return };
        let w = plx_gfx::text::text_width(c.as_ptr(), sz, bold).min(r.w - 12.0);
        let y = plx_gfx::text::text_vcenter_y(sz, bold, r.y + r.h * 0.5);
        let shown = plx_gfx::text::elide(s, (r.w - 12.0).max(10.0), sz, bold, false);
        let Ok(cs) = CString::new(shown) else { return };
        p.text(cs.as_ptr(), r.x + (r.w - w) * 0.5, y, sz, ink, 0, bold);
    }

    /// A cover, cropped to fill `r`, with rounded corners (a circle for an artist).
    fn art(&self, p: Painter, path: &str, r: Rect, rad: f32) {
        p.rrect(r, rad, rad, theme::SURFACE_PANEL());
        if path.is_empty() {
            return;
        }
        let (tex, iw, ih) = plx_ui::widgets::resolve_tex_wh_on(self.model.sid, path, 400, 400, 0);
        if tex == 0 || iw <= 0.0 || ih <= 0.0 {
            return;
        }
        let (ra, ia) = (r.w / r.h, iw / ih);
        let uv = if ia > ra {
            let u = (1.0 - ra / ia) * 0.5;
            [u, 0.0, 1.0 - u, 1.0]
        } else {
            let v = (1.0 - ia / ra) * 0.5;
            [0.0, v, 1.0, 1.0 - v]
        };
        p.tex_uv(tex, uv, r, rad, [1.0, 1.0, 1.0, 1.0]);
    }

    /// The tab row, laid out the way the library pages' header row is: the sections as names (the current one on the
    /// plate) and the library's name read out at the right.
    /// The row of a page that has a name and no sections (Speakers, Up next): the name as plain text in the same row.
    fn title_row(p: Painter, name: &str, measure: &dyn plx_machine::machine::Measure) {
        let spec = PageHeaderSpec { left: vec![HeaderItem { label: name.to_owned(), title: true, ..Default::default() }], ..Default::default() };
        let page = PageHeader::new(spec, &[], measure);
        let layout = page.layout(plx_ui::consts::SCR_W, measure);
        page.draw_with(p, &layout, &TabStrip::new(), 1.0, None, &HeaderSwap::new());
    }

    fn header(&self, measure: &dyn plx_machine::machine::Measure) -> (PageHeader, plx_ui::page_header::HeaderLayout) {
        let t = self.tab_index();
        let left = TABS.iter().enumerate().map(|(i, name)| HeaderItem { label: (*name).to_owned(), selected_plate: i == t, focusable: true, ..Default::default() }).collect();
        let right = if self.model.section_title.is_empty() {
            Vec::new()
        } else {
            vec![HeaderItem { label: self.model.section_title.clone(), readout: true, ..Default::default() }]
        };
        let page = PageHeader::new(PageHeaderSpec { left, right, ..Default::default() }, &[], measure);
        let layout = page.layout(plx_ui::consts::SCR_W, measure);
        (page, layout)
    }

    /// A square card with its caption. `focused` frames the cover only: the text stays as it is.
    fn card(&self, p: Painter, x: f32, y: f32, w: f32, item: &MusicItem, focused: bool) {
        let line2 = match item.kind {
            MusicKind::Artist => {
                if item.leaf_count > 0 { format!("{} albums", item.leaf_count) } else { String::new() }
            }
            MusicKind::Playlist => {
                if item.leaf_count > 0 { format!("{} tracks", item.leaf_count) } else { String::new() }
            }
            MusicKind::Album => {
                if item.year > 0 { format!("{} \u{b7} {}", item.parent_title, item.year) } else { item.parent_title.clone() }
            }
            _ => item.grandparent_title.clone(),
        };
        self.card_with(p, x, y, w, item, focused, &line2);
    }

    /// `card` with its second caption line given.
    fn card_with(&self, p: Painter, x: f32, y: f32, w: f32, item: &MusicItem, focused: bool, line2: &str) {
        let circle = item.kind == MusicKind::Artist;
        let rad = if circle { w * 0.5 } else { 10.0 };
        if focused {
            let pad = 7.0;
            p.rrect(Rect::new(x - pad, y - pad, w + 2.0 * pad, w + 2.0 * pad), rad + pad, rad + pad, theme::ACCENT());
        }
        self.art(p, item.cover(), Rect::new(x, y, w, w), rad);
        let top = y + w + 14.0;
        Self::text(p, &item.title, x + 4.0, top + 20.0, theme::size::CAPTION, theme::TEXT_PRIMARY(), 1, w - 8.0);
        Self::text(p, line2, x + 4.0, top + 48.0, theme::size::MICRO, theme::TEXT_SECONDARY(), 0, w - 8.0);
    }

    fn draw_home(&self, p: Painter, active: bool) {
        let w = card_w();
        if self.model.hubs.is_empty() {
            Self::text(p, "Nothing to show yet.", LEFT, GRID_TOP + 60.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 800.0);
            return;
        }
        for (hi, hub) in self.model.hubs.iter().enumerate().skip(self.hub_first).take(2) {
            let y0 = GRID_TOP + (hi - self.hub_first) as f32 * 380.0;
            Self::text(p, &hub.title, LEFT, y0, theme::size::BODY, theme::TEXT_PRIMARY(), 1, 900.0);
            // the row scrolls so the focused card is in view
            let first = if hi == self.hub_row { self.hub_col.saturating_sub(COLS - 1) } else { 0 };
            for (ci, item) in hub.items.iter().enumerate().skip(first).take(COLS) {
                let x = LEFT + (ci - first) as f32 * (w + GRID_GAP);
                self.card(p, x, y0 + 36.0, w, item, active && !self.tabs && hi == self.hub_row && ci == self.hub_col);
            }
        }
    }

    fn draw_grid(&self, p: Painter, active: bool) {
        let w = card_w();
        let items = self.list();
        if items.is_empty() {
            self.draw_empty(p);
            return;
        }
        let s0 = self.scroll.pos;
        let first = (s0 / CARD_PITCH_Y).floor().max(0.0) as usize;
        for r in first..first + Self::grid_visible_rows() + 2 {
            for c in 0..COLS {
                let i = r * COLS + c;
                let Some(item) = items.get(i) else { break };
                let y = self.top() + r as f32 * CARD_PITCH_Y - s0;
                if y > SCR_H {
                    break;
                }
                self.card(p, LEFT + c as f32 * (w + GRID_GAP), y, w, item, active && !self.tabs && i == self.cur);
            }
        }
    }

    fn draw_empty(&self, p: Painter) {
        let text = match self.key().and_then(|k| self.model.lists.get(&k)) {
            Some(l) if l.failed => "That could not be loaded.",
            Some(l) if l.loaded => "Nothing here.",
            _ => "Loading\u{2026}",
        };
        Self::text(p, text, LEFT, self.top() + 60.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 800.0);
    }

    fn fmt_time(ms: i64) -> String {
        let s = (ms.max(0) / 1000) as i64;
        format!("{}:{:02}", s / 60, s % 60)
    }

    /// A track row: number, title (and artist when asked), rating, time.
    #[allow(clippy::too_many_arguments)]
    fn track_row(&self, p: Painter, x: f32, y: f32, w: f32, i: usize, t: &MusicItem, focused: bool, with_artist: bool) {
        let playing = self.model.now.as_ref().is_some_and(|n| n.item.rk == t.rk);
        if focused {
            p.rrect(Rect::new(x, y, w, 60.0), 8.0, 8.0, theme::ACCENT());
        }
        let (ink, sub) = if focused { (theme::ACCENT_INK(), theme::ACCENT_INK()) } else { (theme::TEXT_PRIMARY(), theme::TEXT_SECONDARY()) };
        let mark = if playing { ">".to_string() } else if t.index > 0 { t.index.to_string() } else { (i + 1).to_string() };
        let mark_ink = if playing && !focused { theme::RAIL_CURRENT() } else { sub };
        Self::text(p, &mark, x + 16.0, y + 30.0, theme::size::CAPTION, mark_ink, 0, 50.0);
        let words = self.model.lyric_known.get(&t.rk).copied().unwrap_or(false);
        let title_w = w - if words { 460.0 } else { 330.0 };
        if words {
            let ink = if focused { theme::ACCENT_INK() } else { theme::RAIL_CURRENT() };
            Self::text(p, "Lyrics", x + w - 440.0, y + 30.0, theme::size::MICRO, ink, 0, 120.0);
        }
        if with_artist {
            Self::text(p, &t.title, x + 80.0, y + 20.0, theme::size::CAPTION, ink, 1, title_w);
            let line = if t.parent_title.is_empty() { t.grandparent_title.clone() } else { format!("{} \u{b7} {}", t.grandparent_title, t.parent_title) };
            Self::text(p, &line, x + 80.0, y + 44.0, theme::size::MICRO, sub, 0, title_w);
        } else {
            Self::text(p, &t.title, x + 80.0, y + 30.0, theme::size::CAPTION, ink, 1, title_w);
        }
        if t.user_rating > 0.0 {
            let stars = format!("{:.1} stars", t.user_rating / 2.0);
            Self::text(p, &stars, x + w - 300.0, y + 30.0, theme::size::MICRO, if focused { theme::ACCENT_INK() } else { theme::RAIL_CURRENT() }, 0, 150.0);
        }
        Self::text(p, &Self::fmt_time(t.duration_ms), x + w - 120.0, y + 30.0, theme::size::MICRO, sub, 0, 100.0);
    }

    fn draw_tracks(&self, p: Painter, active: bool) {
        let items = self.list();
        if items.is_empty() {
            self.draw_empty(p);
            return;
        }
        let rows = Self::rows_from(GRID_TOP, 64.0);
        for (k, t) in items.iter().enumerate().skip(self.first).take(rows) {
            let y = GRID_TOP + (k - self.first) as f32 * 64.0;
            self.track_row(p, LEFT, y, RIGHT - LEFT, k, t, active && !self.tabs && k == self.cur, true);
        }
    }

    fn button(p: Painter, x: f32, y: f32, w: f32, label: &str, focused: bool) {
        let r = Rect::new(x, y, w, 56.0);
        p.rrect(r, 28.0, 28.0, if focused { theme::ACCENT() } else { theme::with_a(theme::TEXT_PRIMARY(), 0.14) });
        Self::centred(p, label, r, theme::size::CAPTION, if focused { theme::ACCENT_INK() } else { theme::TEXT_PRIMARY() }, 1);
    }

    /// A round button wearing an icon: Play and Shuffle on an artist or album page.
    fn icon_button(p: Painter, x: f32, y: f32, icon: plx_ui::icons::Icon, focused: bool) {
        let r = Rect::new(x, y, 72.0, 72.0);
        p.rrect(r, 36.0, 36.0, if focused { theme::ACCENT() } else { theme::with_a(theme::TEXT_PRIMARY(), 0.14) });
        let d = 34.0;
        plx_ui::icons::draw(p, icon, Rect::new(r.x + (r.w - d) * 0.5, r.y + (r.h - d) * 0.5, d, d), if focused { theme::ACCENT_INK() } else { theme::TEXT_PRIMARY() });
    }

    /// Play and Shuffle side by side (Left / Right moves between them).
    fn play_shuffle(p: Painter, x: f32, y: f32, cur: usize, active: bool) {
        Self::icon_button(p, x, y, plx_ui::icons::Icon::Play, active && cur == 0);
        Self::icon_button(p, x + 92.0, y, plx_ui::icons::Icon::Shuffle, active && cur == 1);
    }

    /// The keys of that pair of buttons, and the way down to the list and back up. True when it took the key.
    fn buttons_key(&mut self, key: Key) -> bool {
        if self.cur < 2 {
            match key {
                Key::Right => self.cur = 1,
                Key::Left if self.cur == 1 => self.cur = 0,
                Key::Down => {
                    if self.len() > 2 {
                        self.btn = self.cur;
                        self.cur = 2;
                    }
                }
                Key::Up | Key::Left => return key == Key::Up,
                _ => return false,
            }
            true
        } else if key == Key::Up && self.cur == 2 {
            self.cur = self.btn.min(1);
            true
        } else {
            false
        }
    }

    fn draw_album(&self, p: Painter, album: &MusicItem, active: bool) {
        let cover = Rect::new(LEFT, TOP - 20.0, 460.0, 460.0);
        self.art(p, album.cover(), cover, 14.0);
        let tracks = self.list();
        let x = LEFT + 520.0;
        Self::text(p, &album.title, x, TOP + 20.0, 56, theme::TEXT_PRIMARY(), 1, RIGHT - x);
        Self::text(p, if album.kind == MusicKind::Playlist { "Playlist" } else { &album.parent_title }, x, TOP + 78.0, theme::size::BODY, theme::RAIL_CURRENT(), 0, RIGHT - x);
        let mut meta = Vec::new();
        if album.year > 0 {
            meta.push(album.year.to_string());
        }
        if let Some(g) = album.genres.first() {
            meta.push(g.clone());
        }
        if !tracks.is_empty() {
            let total: i64 = tracks.iter().map(|t| t.duration_ms).sum();
            meta.push(format!("{} tracks, {} min", tracks.len(), total / 60_000));
            if let Some(t) = tracks.first().filter(|_| album.kind != MusicKind::Playlist) {
                if !t.codec.is_empty() {
                    meta.push(t.quality_label());
                }
            }
        }
        Self::text(p, &meta.join("  \u{b7}  "), x, TOP + 120.0, theme::size::CAPTION, theme::TEXT_SECONDARY(), 0, RIGHT - x);
        Self::play_shuffle(p, x, TOP + 152.0, self.cur, active);
        if tracks.is_empty() {
            Self::text(p, if self.model.lists.contains_key(&format!("album:{}", album.rk)) { "No tracks." } else { "Loading\u{2026}" }, x, TOP + 280.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 600.0);
            return;
        }
        let rows = 7usize;
        let first = self.first.min(tracks.len().saturating_sub(rows));
        let start = if self.cur >= 2 { first } else { 0 };
        for (k, t) in tracks.iter().enumerate().skip(start).take(rows) {
            let y = TOP + 240.0 + (k - start) as f32 * 64.0;
            self.track_row(p, x, y, RIGHT - x, k, t, active && self.cur == k + 2, false);
        }
    }

    fn draw_artist(&self, p: Painter, artist: &MusicItem, active: bool) {
        let albums = self.list();
        let w = card_w();
        let s0 = self.scroll.pos;
        // the header scrolls away with the first rows
        if s0 < ARTIST_HEADER {
            let dy = -s0;
            let portrait = Rect::new(LEFT, TOP - 10.0 + dy, 200.0, 200.0);
            self.art(p, artist.cover(), portrait, 100.0);
            let x = LEFT + 250.0;
            Self::text(p, &artist.title, x, TOP + 36.0 + dy, 64, theme::TEXT_PRIMARY(), 1, RIGHT - x);
            let mut meta = Vec::new();
            if let Some(g) = artist.genres.first() {
                meta.push(g.clone());
            }
            if !albums.is_empty() {
                meta.push(format!("{} albums", albums.len()));
            }
            Self::text(p, &meta.join("  \u{b7}  "), x, TOP + 88.0 + dy, theme::size::CAPTION, theme::TEXT_SECONDARY(), 0, RIGHT - x);
            Self::play_shuffle(p, x, TOP + 120.0 + dy, self.cur, active);
        }
        if albums.is_empty() {
            let msg = if self.model.lists.contains_key(&format!("artist:{}", artist.rk)) { "No albums." } else { "Loading\u{2026}" };
            Self::text(p, msg, LEFT, TOP + 300.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 600.0);
            return;
        }
        let first = ((s0 - ARTIST_HEADER) / CARD_PITCH_Y).floor().max(0.0) as usize;
        for r in first..first + Self::grid_visible_rows() + 2 {
            for c in 0..COLS {
                let i = r * COLS + c;
                let Some(a) = albums.get(i) else { break };
                let y = TOP + ARTIST_HEADER + r as f32 * CARD_PITCH_Y - s0;
                if y > SCR_H {
                    break;
                }
                let line = match (a.year > 0, a.leaf_count > 0) {
                    (true, true) => format!("{}  \u{b7}  {} tracks", a.year, a.leaf_count),
                    (true, false) => a.year.to_string(),
                    (false, true) => format!("{} tracks", a.leaf_count),
                    _ => String::new(),
                };
                self.card_with(p, LEFT + c as f32 * (w + GRID_GAP), y, w, a, active && self.cur == i + 2, &line);
            }
        }
    }

    fn draw_speakers(&self, p: Painter, active: bool) {
        let rows = self.speaker_rows();
        let visible = Self::rows_from(GRID_TOP, 64.0) - 1;
        let mut shown = 0;
        for (k, row) in rows.iter().enumerate().skip(self.first).take(visible) {
            shown += 1;
            let y = GRID_TOP + (k - self.first) as f32 * 64.0;
            let f = active && k == self.cur;
            if f {
                p.rrect(Rect::new(LEFT, y, RIGHT - LEFT, 60.0), 8.0, 8.0, theme::ACCENT());
            }
            let ink = if f { theme::ACCENT_INK() } else { theme::TEXT_PRIMARY() };
            let sub = if f { theme::ACCENT_INK() } else { theme::TEXT_SECONDARY() };
            // where the music plays is marked with a bare check, as a picker marks the current choice
            let mark = |on: bool| {
                if on {
                    plx_ui::icons::draw(p, plx_ui::icons::Icon::Check, Rect::new(LEFT + 16.0, y + 14.0, 32.0, 32.0), if f { theme::ACCENT_INK() } else { theme::RAIL_CURRENT() });
                }
            };
            let volume = |v: i32, busy: bool| {
                let t = if busy {
                    "Updating\u{2026}".to_owned()
                } else if f && self.adjust {
                    format!("\u{2039}  Volume {v}  \u{203a}")
                } else {
                    format!("Volume {v}")
                };
                Self::text(p, &t, RIGHT - 340.0, y + 30.0, theme::size::CAPTION, sub, 0, 320.0);
            };
            match row {
                SRow::Tv => {
                    mark(self.model.output.is_empty());
                    Self::text(p, "This TV", LEFT + 80.0, y + 30.0, theme::size::CAPTION, ink, 1, 560.0);
                }
                SRow::Room(i) => {
                    let s = &self.model.speakers[*i];
                    mark(s.current);
                    Self::text(p, &s.name, LEFT + 80.0, y + 30.0, theme::size::CAPTION, ink, 1, 560.0);
                    if s.busy || s.volume >= 0 {
                        volume(s.volume, s.busy);
                    }
                }
                SRow::Group => {
                    Self::text(p, "All speakers together", LEFT + 80.0, y + 30.0, theme::size::CAPTION, ink, 1, 700.0);
                    volume(self.model.group_volume.max(0), false);
                }
            }
        }
        let y = GRID_TOP + shown as f32 * 64.0 + 20.0;
        if self.model.scanning {
            Self::text(p, "Looking for speakers\u{2026}", LEFT, y, theme::size::CAPTION, theme::TEXT_TERTIARY(), 0, 800.0);
        } else if self.model.speakers.is_empty() {
            Self::text(p, "No Sonos speakers were found on this network.", LEFT, y, theme::size::CAPTION, theme::TEXT_TERTIARY(), 0, 1000.0);
        } else if self.adjust {
            Self::text(p, "Left / Right to change the volume, OK when done", LEFT, y, theme::size::MICRO, theme::TEXT_TERTIARY(), 0, 1500.0);
        } else {
            Self::text(p, "OK to add or remove a speaker, Right to change its volume", LEFT, y, theme::size::MICRO, theme::TEXT_TERTIARY(), 0, 1500.0);
        }
    }

    fn draw_queue(&self, p: Painter, active: bool) {
        let q = &self.model.queue;
        if q.is_empty() {
            Self::text(p, "The queue is empty.", LEFT, GRID_TOP + 60.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 800.0);
            return;
        }
        let rows = Self::rows_from(GRID_TOP, 64.0) - 1;
        for (k, t) in q.iter().enumerate().skip(self.first).take(rows) {
            let y = GRID_TOP + (k - self.first) as f32 * 64.0;
            self.track_row(p, LEFT, y, RIGHT - LEFT, k, t, active && k == self.cur, true);
        }
    }

    fn draw_now_playing(&self, p: Painter, active: bool) {
        let Some(now) = self.model.now.as_ref() else {
            Self::text(p, "Nothing is playing.", LEFT, 400.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 800.0);
            return;
        };
        let it = &now.item;
        let art = Rect::new(LEFT + 40.0, 170.0, 640.0, 640.0);
        match now.lyrics.as_deref().filter(|_| self.lyrics_on) {
            Some(words) => Self::draw_lyrics(p, art, words, now.pos_ms, now.duration_ms),
            None => self.art(p, it.cover(), art, 16.0),
        }
        let x = LEFT + 780.0;
        let w = RIGHT - x;
        Self::text(p, &it.title, x, 220.0, 60, theme::TEXT_PRIMARY(), 1, w);
        Self::text(p, it.artist(), x, 290.0, 34, theme::RAIL_CURRENT(), 0, w);
        Self::text(p, &it.parent_title, x, 336.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, w);
        if !it.codec.is_empty() {
            Self::text(p, &it.quality_label(), x, 378.0, theme::size::MICRO, theme::TEXT_TERTIARY(), 0, w);
        }
        // the words are there to be shown
        if now.lyrics.is_some() {
            let hint = if self.lyrics_on { "Green: the cover" } else { "Lyrics: Green, or the button below" };
            let hw = CString::new(hint).map_or(0.0, |c| plx_gfx::text::text_width(c.as_ptr(), theme::size::MICRO, 0));
            Self::text(p, hint, x + w - hw, 378.0, theme::size::MICRO, theme::RAIL_CURRENT(), 0, 300.0);
        }
        // where it plays: every speaker by name (nothing is said for this TV)
        if !self.model.output.is_empty() {
            Self::text(p, &format!("Playing on {}", self.model.output), x, 410.0, theme::size::MICRO, theme::RAIL_CURRENT(), 1, w);
        }
        // the progress bar, or what is being waited for
        let by = 440.0;
        let focused = active && self.np_row == 0;
        p.rrect(Rect::new(x, by, w, 8.0), 4.0, 4.0, theme::with_a(theme::TEXT_PRIMARY(), 0.22));
        if !now.status.is_empty() {
            if now.progress >= 0.0 {
                p.rrect(Rect::new(x, by, (w * now.progress.clamp(0.0, 1.0)).max(8.0), 8.0), 4.0, 4.0, theme::RAIL_CURRENT());
            } else {
                // not known how long: a mark that travels along the bar
                let travel = (now.anim % 16) as f32 / 16.0;
                let seg = 180.0;
                p.rrect(Rect::new(x + (w - seg) * travel, by, seg, 8.0), 4.0, 4.0, theme::RAIL_CURRENT());
            }
            let dots = ".".repeat((now.anim % 4) as usize);
            Self::text(p, &format!("{}{}", now.status, dots), x, by + 40.0, theme::size::CAPTION, theme::RAIL_CURRENT(), 1, w);
        } else {
            let frac = if now.duration_ms > 0 { (now.pos_ms as f32 / now.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
            p.rrect(Rect::new(x, by, (w * frac).max(8.0), 8.0), 4.0, 4.0, theme::RAIL_CURRENT());
            if focused {
                p.rrect(Rect::new(x + w * frac - 12.0, by - 8.0, 24.0, 24.0), 12.0, 12.0, theme::ACCENT());
            }
            Self::text(p, &Self::fmt_time(now.pos_ms), x, by + 38.0, theme::size::MICRO, theme::TEXT_SECONDARY(), 0, 200.0);
            let left = format!("-{}", Self::fmt_time((now.duration_ms - now.pos_ms).max(0)));
            // right-aligned to the end of the bar
            let lw = CString::new(left.as_str()).map_or(0.0, |c| plx_gfx::text::text_width(c.as_ptr(), theme::size::MICRO, 0));
            Self::text(p, &left, x + w - lw, by + 38.0, theme::size::MICRO, theme::TEXT_SECONDARY(), 0, 200.0);
        }
        // the transport: shuffle, previous, play/pause, next, repeat, all as icons
        use plx_ui::icons::Icon;
        let repeat = self.model.repeat;
        let ons = [self.model.shuffle, false, false, false, repeat != crate::music::Repeat::Off];
        let ty = 508.0;
        // spread across the width of the bar: the first under its start, the last under its end
        let sizes = [80.0f32, 80.0, 104.0, 80.0, 80.0];
        let gap = ((w - sizes.iter().sum::<f32>()) / 4.0).max(16.0);
        let mut cx = x;
        for (i, on) in ons.iter().enumerate() {
            let big = i == 2;
            let d = sizes[i];
            let r = Rect::new(cx, ty + if big { 0.0 } else { 12.0 }, d, d);
            let f = active && self.np_row == 1 && self.np_col == i;
            p.rrect(r, d * 0.5, d * 0.5, if f { theme::ACCENT() } else if *on { theme::with_a(theme::RAIL_CURRENT(), 0.45) } else { theme::with_a(theme::TEXT_PRIMARY(), 0.14) });
            let ink = if f { theme::ACCENT_INK() } else { theme::TEXT_PRIMARY() };
            let icon = match i {
                0 => Icon::Shuffle,
                1 => Icon::Previous,
                2 => if now.playing { Icon::Pause } else { Icon::Play },
                3 => Icon::Next,
                _ => Icon::Repeat,
            };
            let g = if big { 46.0 } else { 36.0 };
            plx_ui::icons::draw(p, icon, Rect::new(r.x + (d - g) * 0.5, r.y + (d - g) * 0.5, g, g), ink);
            // repeat one track: a small 1 on the icon
            if i == 4 && repeat == crate::music::Repeat::One {
                let badge = Rect::new(r.x + d - 30.0, r.y + d - 30.0, 24.0, 24.0);
                p.rrect(badge, 12.0, 12.0, theme::RAIL_CURRENT());
                Self::centred(p, "1", badge, theme::size::MICRO, theme::ACCENT_INK(), 1);
            }
            cx += d + gap;
        }
        // the rating: five stars in half steps, drawn (a font may lack the glyph)
        let ry = 770.0;
        let rf = active && self.np_row == 3;
        let shown = if rf { self.stars } else if it.user_rating > 0.0 { it.user_rating as i32 } else { 0 };
        if rf {
            p.rrect(Rect::new(x - 12.0, ry - 12.0, 400.0, 60.0), 14.0, 14.0, theme::with_a(theme::TEXT_PRIMARY(), 0.14));
        }
        for k in 0..5i32 {
            let sx = x + 8.0 + k as f32 * 70.0;
            p.rrect(Rect::new(sx, ry, 36.0, 36.0), 18.0, 18.0, theme::with_a(theme::TEXT_PRIMARY(), 0.25));
            if shown >= 2 * (k + 1) {
                p.rrect(Rect::new(sx, ry, 36.0, 36.0), 18.0, 18.0, theme::RAIL_CURRENT());
            } else if shown == 2 * k + 1 {
                p.rrect(Rect::new(sx, ry, 18.0, 36.0), 9.0, 9.0, theme::RAIL_CURRENT());
            }
        }
        Self::text(p, if rf { "Left / Right to rate, OK to save" } else { "Your rating" }, x + 420.0, ry + 18.0, theme::size::MICRO, theme::TEXT_TERTIARY(), 0, 360.0);
        // queue and stop
        let bgap = 8.0;
        let bw = ((w - 5.0 * bgap) / 6.0).min(164.0);
        // the words: what the button does, or that there are none
        let words = match (now.lyrics.is_some(), self.model.lyric_known.get(&it.rk)) {
            (true, _) if self.lyrics_on => "Cover",
            (true, _) => "Lyrics",
            (false, Some(false)) => "No lyrics",
            (false, _) => "Lyrics",
        };
        for (i, label) in ["Queue", "Radio", words, "Speakers", "Screen off", "Stop"].iter().enumerate() {
            let f = active && self.np_row == 2 && self.np_col == i;
            Self::button(p, x + i as f32 * (bw + bgap), 650.0, bw, label, f);
        }
        // what comes next
        if let Some(next) = self.model.queue.get(self.model.qpos + 1) {
            Self::text(p, "NEXT", x, 880.0, theme::size::MICRO, theme::TEXT_TERTIARY(), 1, 200.0);
            Self::text(p, &format!("{}  \u{b7}  {}", next.title, next.artist()), x, 912.0, theme::size::CAPTION, theme::TEXT_SECONDARY(), 0, w);
        }
    }

    /// `s` broken into rows of at most `max_w` (a word longer than that keeps a row of its own).
    fn wrap(s: &str, max_w: f32, sz: i32, bold: i32) -> Vec<String> {
        let mut rows: Vec<String> = Vec::new();
        let mut cur = String::new();
        for word in s.split_whitespace() {
            let cand = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
            let fits = CString::new(cand.as_str()).map_or(true, |c| plx_gfx::text::text_width(c.as_ptr(), sz, bold) <= max_w);
            if fits || cur.is_empty() {
                cur = cand;
            } else {
                rows.push(std::mem::take(&mut cur));
                cur = word.to_owned();
            }
        }
        if !cur.is_empty() || rows.is_empty() {
            rows.push(cur);
        }
        rows
    }

    /// The words of the song in `r`: the line being sung large and bright in the upper part, the ones before it dim
    /// above and the ones to come below. Words that carry no times scroll with how far through the track it is.
    fn draw_lyrics(p: Painter, r: Rect, words: &Lyrics, pos_ms: i64, dur_ms: i64) {
        p.rrect(r, 16.0, 16.0, theme::scrim(0.62));
        let sz = theme::size::BODY;
        let pad = 32.0;
        let width = r.w - 2.0 * pad;
        let lh = sz as f32 * 1.45;
        let cur = words.current(pos_ms, dur_ms);
        // the rows of the lines near the current one, each remembering which line it belongs to
        let first = cur.saturating_sub(6);
        let last = (cur + 10).min(words.lines.len());
        let mut rows: Vec<(usize, String)> = Vec::new();
        for i in first..last {
            let text = &words.lines[i].text;
            if text.is_empty() {
                rows.push((i, String::new()));
            } else {
                rows.extend(Self::wrap(text, width, sz, if i == cur && words.timed { 1 } else { 0 }).into_iter().map(|t| (i, t)));
            }
        }
        let Some(at) = rows.iter().position(|(i, _)| *i == cur) else { return };
        let anchor = r.y + r.h * 0.38;
        for (k, (i, text)) in rows.iter().enumerate() {
            if text.is_empty() {
                continue;
            }
            let cy = anchor + (k as f32 - at as f32) * lh;
            if cy < r.y + pad * 0.5 || cy > r.y + r.h - pad * 0.5 {
                continue;
            }
            let (ink, bold) = if !words.timed {
                (theme::TEXT_PRIMARY(), 0)
            } else if *i == cur {
                (theme::RAIL_CURRENT(), 1)
            } else if *i < cur {
                (theme::with_a(theme::TEXT_PRIMARY(), 0.38), 0)
            } else {
                (theme::with_a(theme::TEXT_PRIMARY(), 0.78), 0)
            };
            Self::text(p, text, r.x + pad, cy, sz, ink, bold, width);
        }
    }

    /// The strip along the bottom while music plays and Now Playing is not showing.
    fn draw_strip(&self, p: Painter) {
        let Some(now) = self.model.now.as_ref() else { return };
        let r = Rect::new(LEFT, SCR_H - 112.0, RIGHT - LEFT, 84.0);
        p.rrect(r, 42.0, 42.0, theme::scrim(0.82));
        self.art(p, now.item.cover(), Rect::new(r.x + 14.0, r.y + 12.0, 60.0, 60.0), 8.0);
        Self::text(p, &now.item.title, r.x + 92.0, r.y + 28.0, theme::size::CAPTION, theme::TEXT_PRIMARY(), 1, 700.0);
        Self::text(p, now.item.artist(), r.x + 92.0, r.y + 58.0, theme::size::MICRO, theme::TEXT_SECONDARY(), 0, 700.0);
        let frac = if now.duration_ms > 0 { (now.pos_ms as f32 / now.duration_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
        p.rrect(Rect::new(r.x + 840.0, r.y + 40.0, 640.0, 4.0), 2.0, 2.0, theme::with_a(theme::TEXT_PRIMARY(), 0.22));
        p.rrect(Rect::new(r.x + 840.0, r.y + 40.0, (640.0 * frac).max(4.0), 4.0), 2.0, 2.0, theme::RAIL_CURRENT());
        Self::text(p, if !now.status.is_empty() { "Starting" } else if now.playing { "Playing" } else { "Paused" }, r.x + 1500.0, r.y + 42.0, theme::size::MICRO, theme::TEXT_SECONDARY(), 0, 120.0);
    }

    fn draw_status(&self, p: Painter) {
        let text = match self.model.status {
            MusicStatus::Loading => "Loading your music\u{2026}",
            MusicStatus::None => "There is no music library on this server.",
            MusicStatus::Failed => "The music library could not be loaded.",
            MusicStatus::Ready => return,
        };
        Self::text(p, text, LEFT, 540.0, theme::size::BODY, theme::TEXT_SECONDARY(), 0, 1200.0);
    }

    fn focus_rect(&self) -> Rect {
        Rect::new(LEFT, TOP, 300.0, 100.0)
    }
}

impl LogicalState for MusicScreen {
    fn write(&self, c: &mut Canon) {
        c.u32(self.entry.0).u32(self.cur as u32).u32(self.tabs as u32).u32(self.stack.len() as u32).u32(self.hub_row as u32);
        c.f32(self.scroll.pos).f32(self.scroll.vel).f32(self.scroll_to);
    }
    fn probe(&self, out: &mut String) {
        out.push_str(&format!("music status={:?} cur={} hubs={}", self.model.status, self.cur, self.model.hubs.len()));
    }
}

impl<H: ContentLike> Machine<H> for MusicScreen {
    type Ev = ScreenEvent<H>;

    fn step(&mut self, ev: &Self::Ev, cx: &Cx<'_, H>, fx: &mut Effects<'_, H>) -> Handled {
        let holds = cx.focus.current.is_some_and(|k| k.entry == self.entry && k.elem == ELEM);
        match ev {
            ScreenEvent::Enter(_) | ScreenEvent::Uncover | ScreenEvent::StoreChanged(..) => {
                self.want(fx);
                fx.invalidate(Provenance::Nav);
                Handled::Yes
            }
            ScreenEvent::FocusMoved { .. } => {
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            ScreenEvent::Tick(tick) => {
                self.scroll.step(self.scroll_to, plx_ui::consts::K_SCROLL, tick.dt());
                if self.top_level() {
                    let (page, layout) = self.header(cx.measure);
                    let focused = if self.tabs && holds { self.tab_index() as i32 } else { -1 };
                    PageHeader::step(&layout, page.selected(&layout), focused, &mut self.hcaps, &mut self.hpop, tick.dt());
                }
                self.want(fx);
                // an artist's "Play": the tracks have arrived
                if let Some((k, shuffle)) = self.want_play.clone() {
                    if let Some(l) = self.model.lists.get(&k).filter(|l| l.loaded) {
                        let items = l.items.clone();
                        self.want_play = None;
                        Self::out(fx, MusicOut::Play { items, start: 0, shuffle });
                        self.push(View::NowPlaying);
                    }
                }
                // the song Search opened: its album has arrived
                if let Some(rk) = self.want_track.clone() {
                    if let Some(l) = self.key().and_then(|k| self.model.lists.get(&k)).filter(|l| l.loaded) {
                        self.want_track = None;
                        if let Some(start) = l.items.iter().position(|t| t.rk == rk) {
                            let items = l.items.clone();
                            self.fresh = false;
                            self.cur = start + 2;
                            Self::out(fx, MusicOut::Play { items, start, shuffle: false });
                            self.push(View::NowPlaying);
                        }
                    }
                }
                Handled::No
            }
            ScreenEvent::Activate(e) if *e == ELEM => self.key_press(Key::Ok, fx),
            ScreenEvent::PressCommit(_) if holds => self.key_press(Key::Ok, fx),
            // a held OK on a card: play it next
            ScreenEvent::PressHold(_) if holds => {
                let item = match &self.view {
                    View::Home => self.model.hubs.get(self.hub_row).and_then(|h| h.items.get(self.hub_col)).cloned(),
                    View::Tracks => self.list().get(self.cur).cloned(),
                    View::Album(_) if self.cur >= 2 => self.list().get(self.cur - 2).cloned(),
                    _ => None,
                };
                if let Some(item) = item.filter(|i| i.kind == MusicKind::Track) {
                    Self::out(fx, MusicOut::PlayNext { item });
                }
                Handled::Yes
            }
            // Back steps back through the page's own history
            ScreenEvent::Input(input)
                if holds && matches!(input.kind, InputKind::Key { key: Key::Back, edge: Edge::Down, .. }) =>
            {
                if self.tabs {
                    self.tabs = false;
                    fx.invalidate(Provenance::Input);
                    return Handled::Yes;
                }
                if self.adjust {
                    self.adjust = false;
                    fx.invalidate(Provenance::Input);
                    return Handled::Yes;
                }
                if self.pop() {
                    self.want(fx);
                    fx.invalidate(Provenance::Input);
                    Handled::Yes
                } else {
                    Handled::No
                }
            }
            ScreenEvent::Input(input) if holds && matches!(input.kind, InputKind::Key { key: Key::Other, edge: Edge::Down, wcode, .. } if { self.media_key(wcode, fx) }) => {
                fx.invalidate(Provenance::Input);
                Handled::Yes
            }
            // the yellow key blacks the picture out while music plays
            ScreenEvent::Input(input) if holds && matches!(input.kind, InputKind::Key { wcode: 488, edge: Edge::Down, .. }) => {
                if self.model.now.is_some() {
                    Self::out(fx, MusicOut::ScreenOff);
                    fx.invalidate(Provenance::Input);
                }
                Handled::Yes
            }
            // the green key shows the words of the song in place of the cover, and the cover again
            ScreenEvent::Input(input) if holds && matches!(input.kind, InputKind::Key { wcode: 487, edge: Edge::Down, .. }) => {
                if self.view == View::NowPlaying && self.model.now.as_ref().is_some_and(|n| n.lyrics.is_some()) {
                    self.lyrics_on = !self.lyrics_on;
                    fx.invalidate(Provenance::Input);
                }
                Handled::Yes
            }
            // the blue key opens Now Playing
            ScreenEvent::Input(input) if holds && matches!(input.kind, InputKind::Key { wcode: 489, edge: Edge::Down, .. }) => {
                if self.model.now.is_some() && self.view != View::NowPlaying {
                    self.push(View::NowPlaying);
                    fx.invalidate(Provenance::Input);
                }
                Handled::Yes
            }
            ScreenEvent::Input(input) if holds => match input.kind {
                InputKind::Key { key, edge: Edge::Down | Edge::Repeat, at_edge: false, .. }
                    if matches!(key, Key::Up | Key::Down | Key::Left | Key::Right) => self.key_press(key, fx),
                _ => Handled::No,
            },
            _ => Handled::No,
        }
    }
}

impl<H: ContentLike> Focusable<H> for MusicScreen {
    fn groups(&self, _: &Cx<'_, H>, out: &mut Vec<GroupSpec>) {
        out.push(GroupSpec {
            id: GROUP,
            kind: GroupKind::Row { wrap: false },
            seat: Seat::First,
            reachable: AxisMask::BOTH,
            edge: [EdgeRule::Stop, EdgeRule::Stop, EdgeRule::Geometric, EdgeRule::Stop],
            extent: Rect::new(LEFT, TOP, RIGHT - LEFT, 100.0),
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
        if *elem != ELEM {
            return None;
        }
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

impl<H: ContentLike> Screen<H> for MusicScreen {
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
        p.rrect(Rect::new(-200.0, 0.0, plx_ui::consts::SCR_W + 400.0, SCR_H), 0.0, 0.0, theme::SURFACE_APP());
        if self.model.status != MusicStatus::Ready {
            self.draw_status(p);
            return;
        }
        let holds = f.focus.current.is_some_and(|k| k.entry == self.entry && k.elem == ELEM);
        match &self.view {
            View::Home => self.draw_home(p, holds),
            View::Artists | View::Albums | View::Playlists => self.draw_grid(p, holds),
            View::Tracks => self.draw_tracks(p, holds),
            View::Artist(a) => self.draw_artist(p, a, holds),
            View::Album(a) => self.draw_album(p, a, holds),
            View::NowPlaying => self.draw_now_playing(p, holds),
            View::Queue => self.draw_queue(p, holds),
            View::Speakers => self.draw_speakers(p, holds),
            View::Settings => self.draw_settings(p, holds),
        }
        if self.top_level() {
            // the rows of a grid glide up under the tab row: a band of the page's own ground keeps them clear
            p.rrect(Rect::new(-200.0, 0.0, plx_ui::consts::SCR_W + 400.0, GRID_TOP - 12.0), 0.0, 0.0, theme::SURFACE_APP());
            let (page, layout) = self.header(f.measure);
            page.draw_with(p, &layout, &self.hcaps, self.hpop.scale_with(0, f.press), None, &HeaderSwap::new());
        }
        match &self.view {
            View::Speakers => Self::title_row(p, "Speakers", f.measure),
            View::Queue => Self::title_row(p, "Up next", f.measure),
            _ => {}
        }
        if !matches!(self.view, View::NowPlaying) {
            self.draw_strip(p);
        }
        if !self.model.note.is_empty() {
            Self::text(p, &self.model.note, LEFT, SCR_H - 150.0, theme::size::CAPTION, theme::TEXT_PRIMARY(), 1, 1200.0);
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

    fn album(rk: &str) -> MusicItem {
        MusicItem { rk: rk.into(), kind: MusicKind::Album, title: format!("album {rk}"), ..Default::default() }
    }

    fn screen_with_albums(n: usize) -> MusicScreen {
        let mut s = MusicScreen::new(EntryId(1));
        let mut m = MusicModel { status: MusicStatus::Ready, ..Default::default() };
        m.lists.insert("albums".into(), MusicList { items: (0..n).map(|i| album(&i.to_string())).collect(), total: n, loaded: true, ..Default::default() });
        s.input(m);
        s.goto_tab(2);
        s
    }

    /// A host with no stores: the page reads its model from itself.
    struct MusicHost;
    impl crate::registry::ScreenInputsLike for MusicHost {
        fn screen_inputs<'a>(_: &Cx<'a, Self>) -> &'a crate::registry::ScreenInputs {
            crate::registry::caption_fixture()
        }
    }
    impl plx_machine::machine::Host for MusicHost {
        type Arg = crate::registry::SettingsPage;
        type Fx = AppFx;
        type Msg = crate::registry::AppMsg;
        type Elem = u32;
        type Views<'a> = ();
        type Init = crate::registry::NoInit;
        type Memory = crate::registry::PageMemory;
    }

    fn speaker(id: &str, current: bool) -> Speaker {
        Speaker { id: id.into(), name: format!("room {id}"), volume: 20, current, busy: false }
    }

    fn speakers_screen(n: usize, current: &[usize]) -> MusicScreen {
        let mut s = MusicScreen::new(EntryId(1));
        let m = MusicModel { status: MusicStatus::Ready, speakers: (0..n).map(|i| speaker(&i.to_string(), current.contains(&i))).collect(), ..Default::default() };
        s.input(m);
        s.push(View::Speakers);
        s
    }

    /// Press a key on the Speakers page: whether the page handled it, and what it asked the engine for.
    fn press(s: &mut MusicScreen, key: Key) -> (Handled, Vec<MusicOut>) {
        use plx_machine::machine::MachineId;
        use plx_machine::present::Present;
        let mut out: Vec<plx_machine::machine::Stamped<MusicHost>> = Vec::new();
        let mut present = Present::new();
        let mut fx = Effects::new(&mut out, MachineId::Session, &mut present);
        let h = s.speakers_key(key, &mut fx);
        let asked = out.into_iter().filter_map(|f| match f.fx { Fx::App(AppFx::Music(o)) => Some(o), _ => None }).collect();
        (h, asked)
    }

    /// Press OK on a Now Playing action: what it asked the app for.
    fn np_ok(s: &mut MusicScreen, col: usize) -> Vec<MusicOut> {
        use plx_machine::machine::MachineId;
        use plx_machine::present::Present;
        let mut out: Vec<plx_machine::machine::Stamped<MusicHost>> = Vec::new();
        let mut present = Present::new();
        let mut fx = Effects::new(&mut out, MachineId::Session, &mut present);
        s.np_row = 2;
        s.np_col = col;
        s.np_key(Key::Ok, &mut fx);
        out.into_iter().filter_map(|f| match f.fx { Fx::App(AppFx::Music(o)) => Some(o), _ => None }).collect()
    }

    #[test]
    fn lyrics_are_shown_only_when_asked_for_and_never_before_the_server_has_answered() {
        let mut s = MusicScreen::new(EntryId(1));
        assert!(!s.lyrics_on, "the cover is what Now Playing opens on");
        let now = NowPlaying { item: album("1"), ..Default::default() };
        assert!(now.lyrics.is_none(), "nothing to show until the fetch lands");
        s.input(MusicModel { status: MusicStatus::Ready, now: Some(now), ..Default::default() });
    }

    #[test]
    fn the_lyrics_button_swaps_the_cover_for_the_words_and_back_and_does_nothing_without_words() {
        let mut s = MusicScreen::new(EntryId(1));
        let bare = NowPlaying { item: album("1"), ..Default::default() };
        s.input(MusicModel { status: MusicStatus::Ready, now: Some(bare), ..Default::default() });
        np_ok(&mut s, 2);
        assert!(!s.lyrics_on, "a song with no words has nothing to show");
        let sung = NowPlaying { item: album("1"), lyrics: Some(std::sync::Arc::new(Lyrics::default())), ..Default::default() };
        s.input(MusicModel { status: MusicStatus::Ready, now: Some(sung), ..Default::default() });
        assert!(np_ok(&mut s, 2).is_empty(), "it asks nothing of the app");
        assert!(s.lyrics_on);
        np_ok(&mut s, 2);
        assert!(!s.lyrics_on, "pressed again it is the cover");
        assert!(matches!(np_ok(&mut s, 3).as_slice(), [MusicOut::Speakers]), "Speakers moved up one place");
    }

    #[test]
    fn long_words_are_broken_into_rows_and_an_empty_line_is_one_empty_row() {
        let one = MusicScreen::wrap("a short line", 10_000.0, theme::size::BODY, 0);
        assert_eq!(one, ["a short line"]);
        assert_eq!(MusicScreen::wrap("", 100.0, theme::size::BODY, 0), [String::new()]);
        // a word that cannot fit keeps a row of its own
        let rows = MusicScreen::wrap("tiny enormousenormousenormous end", 1.0, theme::size::BODY, 0);
        assert_eq!(rows.concat().replace(' ', ""), "tinyenormousenormousenormousend");
    }

    #[test]
    fn screen_off_asks_the_app_to_black_out_the_whole_screen() {
        let mut s = MusicScreen::new(EntryId(1));
        let now = NowPlaying { item: album("1"), ..Default::default() };
        s.input(MusicModel { status: MusicStatus::Ready, now: Some(now), ..Default::default() });
        s.push(View::NowPlaying);
        assert!(matches!(np_ok(&mut s, 4).as_slice(), [MusicOut::ScreenOff]), "the page paints nothing itself: the sidebar and clock would stay");
    }

    #[test]
    fn left_leaves_the_speakers_page_like_the_other_lists() {
        let mut s = speakers_screen(3, &[1]);
        s.cur = 2;
        assert_eq!(press(&mut s, Key::Left).0, Handled::No);
        s.cur = 0;
        assert_eq!(press(&mut s, Key::Right).0, Handled::No, "no volume on the TV row");
    }

    #[test]
    fn right_starts_a_volume_change_and_ok_ends_it() {
        let mut s = speakers_screen(3, &[1]);
        s.cur = 2;
        let (h, asked) = press(&mut s, Key::Right);
        assert_eq!(h, Handled::Yes);
        assert!(asked.is_empty() && s.adjust, "the first Right only starts it");
        let (_, asked) = press(&mut s, Key::Right);
        assert!(matches!(asked.as_slice(), [MusicOut::SpeakerVolume { id, delta: 4 }] if id == "1"));
        let (_, asked) = press(&mut s, Key::Left);
        assert!(matches!(asked.as_slice(), [MusicOut::SpeakerVolume { delta: -4, .. }]));
        let (_, asked) = press(&mut s, Key::Ok);
        assert!(asked.is_empty() && !s.adjust, "OK ends it without picking the room");
    }

    #[test]
    fn moving_off_a_row_ends_the_volume_change() {
        let mut s = speakers_screen(3, &[0]);
        s.cur = 1;
        press(&mut s, Key::Right);
        assert!(s.adjust);
        press(&mut s, Key::Down);
        assert!(!s.adjust);
    }

    #[test]
    fn a_room_whose_group_is_changing_ignores_ok() {
        let mut s = speakers_screen(2, &[]);
        s.model.speakers[0].busy = true;
        s.cur = 1;
        assert!(press(&mut s, Key::Ok).1.is_empty());
        s.cur = 2;
        assert!(matches!(press(&mut s, Key::Ok).1.as_slice(), [MusicOut::ToggleSpeaker { id }] if id == "1"));
    }

    #[test]
    fn a_long_list_of_speakers_scrolls_with_the_cursor() {
        let mut s = speakers_screen(20, &[0]);
        let visible = MusicScreen::rows_from(GRID_TOP, 64.0) - 1;
        assert!(visible < 21);
        for _ in 0..20 {
            press(&mut s, Key::Down);
        }
        assert_eq!(s.cur, 20);
        assert!(s.first + visible > s.cur && s.cur >= s.first, "the cursor row is on the page");
        for _ in 0..20 {
            press(&mut s, Key::Up);
        }
        assert_eq!((s.cur, s.first), (0, 0));
    }

    #[test]
    fn when_nothing_plays_any_more_now_playing_goes_back_to_the_music_page() {
        let mut s = MusicScreen::new(EntryId(1));
        let m = MusicModel { status: MusicStatus::Ready, ..Default::default() };
        s.input(m.clone());
        s.goto_tab(2);
        s.push(View::NowPlaying);
        let playing = NowPlaying { item: album("1"), ..Default::default() };
        let with_now = MusicModel { now: Some(playing), ..m.clone() };
        s.input(with_now);
        assert_eq!(s.view, View::NowPlaying, "while something plays it stays");
        s.input(MusicModel { note: "Living Room did not start playing.".into(), ..m });
        assert_eq!(s.view, View::Albums, "back where the viewer came from");
        assert!(!s.pop(), "and no Now Playing left behind it");
    }

    #[test]
    fn with_nowhere_to_go_back_to_it_lands_on_the_music_home() {
        let mut s = MusicScreen::new(EntryId(1));
        let m = MusicModel { status: MusicStatus::Ready, ..Default::default() };
        s.input(m.clone());
        s.view = View::NowPlaying;
        s.input(MusicModel { note: "x".into(), ..m });
        assert_eq!(s.view, View::Home);
    }

    #[test]
    fn times_read_as_minutes_and_seconds() {
        assert_eq!(MusicScreen::fmt_time(0), "0:00");
        assert_eq!(MusicScreen::fmt_time(65_000), "1:05");
        assert_eq!(MusicScreen::fmt_time(-5), "0:00");
    }

    #[test]
    fn the_tabs_map_to_views_and_back() {
        let mut s = MusicScreen::new(EntryId(1));
        for t in 0..TABS.len() {
            s.goto_tab(t);
            assert_eq!(s.tab_index(), t);
            assert!(s.top_level());
        }
    }

    #[test]
    fn a_grid_asks_for_its_own_list_once() {
        let mut s = MusicScreen::new(EntryId(1));
        let mut m = MusicModel { status: MusicStatus::Ready, ..Default::default() };
        s.input(m.clone());
        s.goto_tab(2);
        assert_eq!(s.next_load().as_deref(), Some("albums"));
        assert_eq!(s.next_load(), None, "asked once");
        m.lists.insert("albums".into(), MusicList::default());
        s.input(m);
        assert_eq!(s.next_load(), None);
    }

    #[test]
    fn the_cursor_stays_inside_the_list_when_the_list_shrinks() {
        let mut s = screen_with_albums(20);
        s.cur = 19;
        let mut m = s.model.clone();
        m.lists.insert("albums".into(), MusicList { items: (0..5).map(|i| album(&i.to_string())).collect(), total: 5, loaded: true, ..Default::default() });
        s.input(m);
        assert_eq!(s.cur, 4);
    }

    #[test]
    fn an_artist_page_counts_two_buttons_before_its_albums() {
        let mut s = MusicScreen::new(EntryId(1));
        let artist = MusicItem { rk: "7".into(), kind: MusicKind::Artist, ..Default::default() };
        let mut m = MusicModel { status: MusicStatus::Ready, ..Default::default() };
        m.lists.insert("artist:7".into(), MusicList { items: vec![album("1"), album("2"), album("3")], total: 3, loaded: true, ..Default::default() });
        s.input(m);
        s.push(View::Artist(artist));
        assert_eq!(s.len(), 5);
        assert!(s.pop());
        assert!(!s.pop(), "nothing left to go back to");
    }

    #[test]
    fn play_and_shuffle_are_side_by_side_and_down_reaches_the_list() {
        let mut s = MusicScreen::new(EntryId(1));
        let artist = MusicItem { rk: "7".into(), kind: MusicKind::Artist, ..Default::default() };
        let mut m = MusicModel { status: MusicStatus::Ready, ..Default::default() };
        m.lists.insert("artist:7".into(), MusicList { items: vec![album("1"), album("2")], total: 2, loaded: true, ..Default::default() });
        s.input(m);
        s.push(View::Artist(artist));
        assert!(s.buttons_key(Key::Right));
        assert_eq!(s.cur, 1, "Right goes from Play to Shuffle");
        assert!(s.buttons_key(Key::Left));
        assert_eq!(s.cur, 0);
        assert!(s.buttons_key(Key::Right));
        assert!(s.buttons_key(Key::Down));
        assert_eq!(s.cur, 2, "Down from Shuffle lands on the first album");
        assert!(s.buttons_key(Key::Up));
        assert_eq!(s.cur, 1, "and Up returns to the button it left");
        assert!(s.buttons_key(Key::Left));
        assert!(!s.buttons_key(Key::Left), "Left on Play is the page's (the sidebar)");
    }

    fn artist_page(n: usize) -> MusicScreen {
        let mut s = MusicScreen::new(EntryId(1));
        let artist = MusicItem { rk: "7".into(), kind: MusicKind::Artist, ..Default::default() };
        let mut m = MusicModel { status: MusicStatus::Ready, ..Default::default() };
        m.lists.insert("artist:7".into(), MusicList { items: (0..n).map(|i| album(&i.to_string())).collect(), total: n, loaded: true, ..Default::default() });
        s.input(m);
        s.push(View::Artist(artist));
        s
    }

    fn artist_press(s: &mut MusicScreen, key: Key) -> Handled {
        use plx_machine::machine::MachineId;
        use plx_machine::present::Present;
        let mut out: Vec<plx_machine::machine::Stamped<MusicHost>> = Vec::new();
        let mut present = Present::new();
        let mut fx = Effects::new(&mut out, MachineId::Session, &mut present);
        let artist = MusicItem { rk: "7".into(), kind: MusicKind::Artist, ..Default::default() };
        s.artist_key(key, &artist, &mut fx)
    }

    #[test]
    fn an_artist_page_is_a_grid_of_albums_under_play_and_shuffle() {
        let mut s = artist_page(14);
        assert_eq!(s.cur, 0);
        artist_press(&mut s, Key::Down);
        assert_eq!(s.cur, 2, "Down from Play lands on the first album");
        artist_press(&mut s, Key::Right);
        assert_eq!(s.cur, 3, "Right moves along the row");
        artist_press(&mut s, Key::Down);
        assert_eq!(s.cur, 3 + COLS, "Down moves to the row below");
        assert!(s.scroll_to < ARTIST_HEADER, "the second row shows with the header only part way up");
        artist_press(&mut s, Key::Down);
        assert_eq!(s.cur, 3 + 2 * COLS, "and the last row's album under it");
        assert!(s.scroll_to >= ARTIST_HEADER, "the header scrolls away for the rows below");
        artist_press(&mut s, Key::Up);
        artist_press(&mut s, Key::Up);
        assert_eq!(s.cur, 3);
        assert!(s.scroll_to < ARTIST_HEADER, "the header is coming back");
        artist_press(&mut s, Key::Up);
        assert_eq!(s.scroll_to, 0.0, "the first row has the header whole");
        artist_press(&mut s, Key::Up);
        assert_eq!(s.cur, 1, "Up from the first row reaches Shuffle (Play from the first album)");
    }

    #[test]
    fn an_artist_page_leaves_by_the_left_edge_only_from_the_first_column() {
        let mut s = artist_page(14);
        artist_press(&mut s, Key::Down);
        artist_press(&mut s, Key::Right);
        artist_press(&mut s, Key::Left);
        assert_eq!(s.cur, 2);
        let h = artist_press(&mut s, Key::Left);
        assert!(matches!(h, Handled::No), "Left on the first column is the sidebar's");
    }

    #[test]
    fn a_grid_page_glides_to_the_row_the_cursor_moves_to() {
        let mut s = screen_with_albums(40);
        assert_eq!((s.scroll.pos, s.scroll_to), (0.0, 0.0));
        for _ in 0..3 {
            let mut out: Vec<plx_machine::machine::Stamped<MusicHost>> = Vec::new();
            let mut present = plx_machine::present::Present::new();
            let mut fx = Effects::new(&mut out, plx_machine::machine::MachineId::Session, &mut present);
            s.grid_key(Key::Down, &mut fx);
        }
        assert!(s.scroll_to > 0.0, "the page wants to scroll");
        assert_eq!(s.scroll.pos, 0.0, "but it has not jumped there");
        s.scroll.step(s.scroll_to, plx_ui::consts::K_SCROLL, 1.0 / 60.0);
        assert!(s.scroll.pos > 0.0 && s.scroll.pos < s.scroll_to, "it moves a step at a time");
        s.goto_tab(2);
        assert_eq!(s.scroll.pos, 0.0, "a page opened rests at its top");
    }

    #[test]
    fn the_card_width_fits_six_columns_between_the_margins() {
        let w = card_w();
        assert!(w > 100.0);
        assert!(LEFT + COLS as f32 * w + (COLS as f32 - 1.0) * GRID_GAP <= RIGHT + 0.5);
    }
}
