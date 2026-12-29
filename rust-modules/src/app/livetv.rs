//! Amber: Live TV's data - the server's DVR, its channels and the guide grid - and tuning, all off
//! the frame thread. The guide page reads a snapshot of it each frame (`Bridge::livetv_feed`); a
//! tune that lands is played by the frame loop (`take_ready`).

use plx_plex::plex::livetv::{LiveChannel, LiveDvr, LiveProgramme, LiveRule, LiveScheduled, RecordTemplate};
use plx_screens::livetv::{LiveRow, LiveSlot, LiveStatus, LiveTvModel, RecKind, RecordAiring, RecordChoice, RecordForm, RecordOption, LIBRARY};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

#[derive(Default)]
struct Shared {
    status: LiveStatus,
    dvr: Option<LiveDvr>,
    channels: Vec<LiveChannel>,
    grid: Vec<LiveProgramme>,
    loading: bool,
    /// Unix seconds of the last load that answered (or failed).
    loaded_at: i64,
    tuning: Option<String>,
    /// Which tune `tuning` is: a cancelled tune's answer carries an older one ([`land_tune`]).
    tune_id: u32,
    /// The tune in flight replaces a stream that was lost under the player ([`retune`]).
    lost: bool,
    tune_failed: bool,
    ready: Option<plx_data::pms::PmsMovie>,
    /// The guide channel of the live session now playing, and the airing its title was last set
    /// from (`retitle`).
    playing: Option<(String, i64)>,
    /// Amber: the server's recording rules, a passing status line and when it goes, and whether a
    /// record or cancel is in flight.
    rules: Vec<LiveRule>,
    /// Amber: what the server has lined up to record.
    scheduled: Vec<LiveScheduled>,
    note: String,
    note_until: i64,
    recording: bool,
    /// Amber: what the recording page is open for, and what the server offers for it.
    offer: Option<Offer>,
    /// Moves whenever the rules, the schedule or the offer were read again ([`model_stamp`]).
    recorded: u32,
}

/// What the server offers for one programme, for the recording page.
#[derive(Default)]
struct Offer {
    show: String,
    episode: String,
    /// The server answered (or could not be reached): the page stops saying that it is reading.
    landed: bool,
    templates: Vec<RecordTemplate>,
    /// Every film and show library: `(is it films, its id, its name)`.
    libraries: Vec<(bool, String, String)>,
    airings: Vec<LiveProgramme>,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
/// Moves when the sidebar's question - is there Live TV? - may have a new answer.
static GEN: AtomicU32 = AtomicU32::new(0);

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut g = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(from_cache))
}

/// The last guide that answered, kept on disk so a launch knows at once that there is Live TV (the
/// sidebar's entry, Home's On Now row in its place) instead of a few seconds later, when the first
/// load answers and both arrive and shove the page about. The live load still runs at once and
/// replaces it.
#[derive(serde::Serialize, serde::Deserialize)]
struct Cached {
    saved_at: i64,
    dvr: Option<LiveDvr>,
    channels: Vec<LiveChannel>,
    grid: Vec<LiveProgramme>,
}

fn cache_path() -> std::path::PathBuf {
    let dev = std::path::Path::new("/media/developer");
    if dev.is_dir() {
        return dev.join(format!("{}-livetv.json", plx_base::paths::app_id()));
    }
    plx_base::paths::runtime_dir().join("amber-livetv.json")
}

fn from_cache() -> Shared {
    let Some(c) = std::fs::read(cache_path()).ok().and_then(|b| serde_json::from_slice::<Cached>(&b).ok()) else {
        return Shared::default();
    };
    // a week-old guide is no answer to "is there Live TV here" any more
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    if c.dvr.is_none() || now - c.saved_at > 7 * 86_400 {
        return Shared::default();
    }
    plx_base::eventlog::log(&format!("livetv: guide from the last run — channels={} airings={}", c.channels.len(), c.grid.len()));
    Shared { status: LiveStatus::Ready, dvr: c.dvr, channels: c.channels, grid: c.grid, ..Shared::default() }
}

fn save_cache(now: i64) {
    let bytes = with(|s| serde_json::to_vec(&Cached {
        saved_at: now, dvr: s.dvr.clone(), channels: s.channels.clone(), grid: s.grid.clone(),
    }).ok());
    let Some(bytes) = bytes else { return };
    let target = cache_path();
    let tmp = target.with_extension("json.tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &target);
    }
}

/// Has the guide answered (from the last run's copy or the server), so Home's On Now row is decided? The start-up hold
/// waits for it.
pub(crate) fn settled() -> bool {
    with(|s| s.status != LiveStatus::Loading)
}

/// Does the current server have a DVR? (`false` until the first load answers.)
pub(crate) fn available() -> bool {
    with(|s| s.dvr.is_some())
}

pub(crate) fn generation() -> u32 {
    GEN.load(Ordering::Relaxed)
}

/// Load (or refresh) the guide when it is due: at once the first time, then every five minutes
/// while `active` (the guide is on screen), every half hour otherwise; a failure retries after a
/// minute. Cheap when nothing is due. Nothing is due without a server (before sign-in, or while a
/// profile switch has the server revoked): the load would have nothing to ask.
pub(crate) fn tick(now: i64, active: bool) {
    let Some(client) = plx_plex::plex::client_opt() else { return };
    let due = with(|s| {
        if s.loading { return false; }
        let age = now - s.loaded_at;
        let every = match (s.status, active) {
            (LiveStatus::Failed, _) => 60,
            (_, true) => 300,
            _ => 1800,
        };
        if s.loaded_at == 0 || age >= every {
            s.loading = true;
            true
        } else {
            false
        }
    });
    if !due { return; }
    let spawned = std::thread::Builder::new().name("livetv".into()).spawn(move || {
        let dvr = client.livetv_dvrs().map(|d| d.into_iter().next());
        let loaded = match dvr {
            None => Err(()),
            Some(None) => Ok((None, Vec::new(), Vec::new())),
            Some(Some(dvr)) => {
                reload_rules(client);
                let channels = client.livetv_channels(&dvr.epg);
                let grid = client.livetv_grid(&dvr.epg, now - 3600, now + 6 * 3600);
                match (channels, grid) {
                    (Some(c), Some(g)) => Ok((Some(dvr), c, g)),
                    _ => Err(()),
                }
            }
        };
        let had = available();
        let answered = loaded.is_ok();
        with(|s| {
            s.loading = false;
            s.loaded_at = now;
            match loaded {
                Ok((dvr, channels, grid)) => {
                    s.status = if dvr.is_some() { LiveStatus::Ready } else { LiveStatus::None };
                    s.dvr = dvr;
                    s.channels = channels;
                    s.grid = grid;
                }
                Err(()) => {
                    if s.channels.is_empty() { s.status = LiveStatus::Failed; }
                }
            }
        });
        if answered { save_cache(now); }
        if had != available() { GEN.fetch_add(1, Ordering::Relaxed); }
        plx_base::eventlog::log(&format!("livetv: guide loaded — dvr={} channels={} airings={} first={}",
            available(), with(|s| s.channels.len()), with(|s| s.grid.len()),
            with(|s| s.channels.first().map(|c| format!("{}#{}", c.id, c.number)).unwrap_or_default())));
    });
    if spawned.is_err() {
        with(|s| s.loading = false);
    }
}

fn meta_of(p: &LiveProgramme) -> String {
    let mut parts = Vec::new();
    if p.season > 0 || p.episode > 0 { parts.push(format!("S{} E{}", p.season, p.episode)); }
    if p.year > 0 { parts.push(p.year.to_string()); }
    let mins = (p.ends - p.begins) / 60;
    if mins > 0 { parts.push(if mins >= 60 { format!("{}h {}m", mins / 60, mins % 60) } else { format!("{mins}m") }); }
    // `au/M` reads as `M`; a bare country code (`au`, the guide had no rating) reads as nothing
    let rating = p.rating.rsplit('/').next().unwrap_or("").trim();
    let bare_country = rating.len() == 2 && rating.chars().all(|c| c.is_ascii_lowercase());
    if !rating.is_empty() && !bare_country { parts.push(rating.to_string()); }
    parts.join("  \u{b7}  ")
}

/// A cheap fingerprint of everything [`model`] reads: the last load, the tune state and the minute.
/// The guide page rebuilds its snapshot only when this moves. Rebuilding it every frame (every
/// channel against every airing, every title and summary cloned, then compared whole) cost about
/// 8 ms a frame on the TV and held the guide's loop at ~42 Hz with nothing on screen moving.
pub(crate) fn model_stamp(now: i64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    with(|s| {
        s.loaded_at.hash(&mut h);
        (s.status as u8).hash(&mut h);
        s.channels.len().hash(&mut h);
        s.grid.len().hash(&mut h);
        s.tuning.hash(&mut h);
        s.tune_failed.hash(&mut h);
        playing_live().hash(&mut h);
        plx_data::layout::generation().hash(&mut h);
        s.recorded.hash(&mut h);
        (now < s.note_until).hash(&mut h);
        s.note.hash(&mut h);
    });
    (now / 60).hash(&mut h);
    plx_plex::plex::current_server().raw().hash(&mut h);
    h.finish()
}

/// What the guide page draws: every channel with its airings from an hour ago on.
pub(crate) fn model(now: i64) -> LiveTvModel {
    with(|s| {
        let mut rows: Vec<LiveRow> = s.channels.iter().map(|c| LiveRow {
            id: c.id.clone(),
            number: c.number.clone(),
            title: c.title.clone(),
            logo: c.thumb.clone(),
            slots: s.grid.iter().filter(|p| p.channel == c.id && p.ends > now - 3600).map(|p| LiveSlot {
                begins: p.begins,
                ends: p.ends,
                title: p.title.clone(),
                subtitle: p.subtitle.clone(),
                meta: meta_of(p),
                summary: p.summary.clone(),
                art: p.art.clone(),
                poster: p.thumb.clone(),
                record_guid: p.record_guid.clone(),
                episode_guid: p.episode_guid.clone(),
            }).collect(),
        }).filter(|r| !r.slots.is_empty()).collect();
        // the viewer's own order (a stable sort: channels it does not name keep the server's order, after)
        let order = plx_data::layout::get().channel_order;
        if !order.is_empty() { rows.sort_by_key(|r| order.iter().position(|o| *o == r.id).unwrap_or(usize::MAX)); }
        LiveTvModel { status: s.status, rows, tuning: s.tuning.clone(), tune_failed: s.tune_failed,
            sid: plx_plex::plex::current_server().raw(),
            rules: s.rules.iter().map(|r| r.guid.clone()).collect(),
            recs: with_guide(build_recs(&s.rules, &s.scheduled), &s.grid),
            form: s.offer.as_ref().filter(|o| o.landed).map(|o| form_of(o, &s.rules, &s.scheduled, &s.channels)),
            note: if now < s.note_until { s.note.clone() } else { String::new() },
            video: playing_live(),
            playing: if playing_live() { s.playing.as_ref().map(|(c, _)| c.clone()) } else { None } }
    })
}

/// Amber: move the guide channel `id` one place up (`-1`) or down (`1`) among the channels the guide shows,
/// and keep the order.
pub(crate) fn move_channel(id: &str, dir: i32) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let shown: Vec<String> = model(now).rows.into_iter().map(|r| r.id).collect();
    plx_data::layout::update(|l| plx_data::layout::Layout::step(&mut l.channel_order, &shown, id, dir));
}

/// Amber: where a channel another device asked for stands ([`find_channel`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ChannelAt {
    /// The guide has not answered this run, so it cannot be told yet.
    Wait,
    /// The guide has no such channel.
    Unknown,
    Here(String),
}

/// Find the channel `key` addresses (`/livetv/dvrs/<dvr>/channels/<channel>`) in the guide. `fresh`: the
/// guide is the server's answer from this run, not the copy the last one left.
fn find_channel(key: &str, dvr: Option<&LiveDvr>, channels: &[LiveChannel], fresh: bool) -> ChannelAt {
    let missing = if fresh { ChannelAt::Unknown } else { ChannelAt::Wait };
    let Some(asked) = plx_plex::plex::livetv::parse_channel_key(key) else { return ChannelAt::Unknown };
    if dvr.is_none_or(|d| d.key != asked.dvr) { return missing; }
    channels.iter().find(|c| c.id == asked.sent).or_else(|| channels.iter().find(|c| c.id == asked.decoded))
        .map_or(missing, |c| ChannelAt::Here(c.id.clone()))
}

pub(crate) fn channel_at(key: &str) -> ChannelAt {
    with(|s| find_channel(key, s.dvr.as_ref(), &s.channels,
        s.loaded_at != 0 && matches!(s.status, LiveStatus::Ready | LiveStatus::None)))
}

/// Is a channel on its way: being tuned, or tuned and not yet playing?
pub(crate) fn tune_in_flight() -> bool {
    with(|s| s.tuning.is_some() || s.ready.is_some())
}

/// Amber: tune a channel another device asked for. It takes over from a tune still in flight, where the
/// guide's own OK is ignored: the later request is the one meant.
pub(crate) fn tune_asked(channel: String) {
    if with(|s| s.tuning.as_ref() == Some(&channel)) { return; }
    cancel_tune();
    tune(channel);
}

/// Tune `channel` and, when the server answers with a live session, hand it to the frame loop.
/// Amber: set when OK on the picture (or on the playing channel) asks for it full screen; `run` takes it.
static PROMOTE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) fn take_promote() -> bool { PROMOTE.swap(false, std::sync::atomic::Ordering::Relaxed) }

pub(crate) fn tune(channel: String) {
    // the box's own OK (no channel), or the channel already playing: go full screen rather than tune again
    if playing_live() && (channel.is_empty() || with(|s| s.playing.as_ref().is_some_and(|(c, _)| *c == channel))) {
        PROMOTE.store(true, std::sync::atomic::Ordering::Relaxed);
        return;
    }
    if channel.is_empty() { return; }
    let Some(dvr) = with(|s| {
        if s.tuning.is_some() { return None; }
        s.tuning = Some(channel.clone());
        s.lost = false;
        s.tune_failed = false;
        s.dvr.clone()
    }) else { return };
    let id = with(|s| s.tune_id);
    plx_data::layout::note_recent_channel(&channel);
    let title = with(|s| s.channels.iter().find(|c| c.id == channel).map(|c| c.title.clone()).unwrap_or_default());
    // The forms this channel goes by: the guide's id first (what Plex Web sends), then the tuner's.
    let candidates: Vec<String> = with(|s| {
        let mut out: Vec<String> = vec![channel.clone()];
        if let Some(d) = s.dvr.as_ref() {
            for (lineup, device, key) in &d.mappings {
                if *lineup == channel { out.push(device.clone()); out.push(key.clone()); }
            }
        }
        if let Some(c) = s.channels.iter().find(|c| c.id == channel) {
            out.push(c.number.clone());
            out.push(c.grid_key.clone());
        }
        let mut seen = std::collections::HashSet::new();
        out.retain(|c| !c.is_empty() && seen.insert(c.clone()));
        out
    });
    // the server is read HERE, on the frame thread: a worker reads no statics
    let sid = plx_plex::plex::current_server();
    let tuned = channel.clone();
    let spawned = std::thread::Builder::new().name("livetv-tune".into()).spawn(move || {
        let client = plx_plex::plex::client();
        let session = client.livetv_tune_any(&dvr.key, &candidates);
        // The session's own record carries the Media/Part the player is built from; a live
        // airing is played as a one-off item (no queue, no resume), addressed by its session path.
        if let Err(why) = &session {
            plx_base::eventlog::log(&format!("livetv: tune refused - {why}"));
        }
        let item = session.as_deref().ok().map(|path| {
            let mut m = client.metadata(path).map(|it| plx_data::pms::parse_item(&it, sid)).unwrap_or_default();
            m.sid = sid;
            m.rk = path.to_string();
            if m.part.is_empty() { m.part = path.to_string(); }
            m.kind = 0;
            m.resume_ms = 0;
            if !title.is_empty() {
                m.title = if m.title.is_empty() { title.clone() } else { format!("{} · {}", title, m.title) };
            }
            m
        });
        plx_base::eventlog::log(&format!("livetv: tune {} -> {}", if item.is_some() { "ok" } else { "failed" },
            item.as_ref().map_or("-".to_string(), |m| format!("session (part {})", if m.part == m.rk { "fallback" } else { "from record" }))));
        if !land_tune(id, tuned, item) {
            // given up meanwhile: let the server have its tuner back rather than wait for it to notice
            if let Some(grab) = session.ok().and_then(|path| plx_plex::plex::livetv::playback_session_for(&path)) {
                let stopped = client.transcode_stop(&grab);
                plx_base::eventlog::log(&format!("livetv: cancelled tune answered - session released ok={stopped}"));
            }
        }
    });
    if spawned.is_err() {
        land_tune(id, String::new(), None);
    }
}

/// Take the answer of tune `id`: the session to play, or a failure. False, changing nothing, when that
/// tune was cancelled ([`cancel_tune`]) - another may be in flight by now.
fn land_tune(id: u32, channel: String, item: Option<plx_data::pms::PmsMovie>) -> bool {
    with(|s| {
        if s.tune_id != id || s.tuning.is_none() { return false; }
        s.tuning = None;
        s.lost = false;
        match item {
            Some(m) => {
                s.ready = Some(m);
                // no airing shown yet: the first `retitle` once it plays names the one on now
                s.playing = Some((channel, 0));
            }
            None => s.tune_failed = true,
        }
        true
    })
}

/// Amber: BACK while the tuning screen is up: give the tune up, so the screen goes and the channel does
/// not start when the server answers. A channel already playing (in the guide's box, or under a channel
/// change) plays on. True when the press was the tuning screen's; false when nothing was being tuned, or
/// when the tune was replacing a stream lost under the player - that BACK also leaves the player.
pub(crate) fn cancel_tune() -> bool {
    let Some((channel, lost)) = with(|s| {
        let channel = s.tuning.take()?;
        s.tune_id = s.tune_id.wrapping_add(1);
        s.ready = None;
        Some((channel, std::mem::take(&mut s.lost)))
    }) else { return false };
    plx_base::eventlog::log(&format!("livetv: tune of channel {channel} cancelled"));
    !lost
}

/// Amber: how much a channel's source must have buffered before its start plays, or `None` for a source
/// that needs no hold. A broadcast tuner (a plain channel number: "102") delivers in real time and has no
/// lead to spend, so a pause in its feed freezes the picture; a generated or streamed channel (ErsatzTV: ids
/// like `C2.146.ersatztv.org`) is served well ahead. The channel is the one just tuned (`playing`).
pub(crate) fn start_hold_ms() -> Option<u32> {
    with(|s| s.playing.as_ref().map(|(c, _)| source_hold_ms(c))).flatten()
}

fn source_hold_ms(channel_id: &str) -> Option<u32> {
    let broadcast = !channel_id.is_empty() && channel_id.chars().all(|c| c.is_ascii_digit() || c == '.') && !channel_id.contains("..");
    if broadcast { Some(10_000) } else { None }
}

/// A tuned session ready to play, as the row the player starts from.
pub(crate) fn take_ready() -> Option<plx_data::pms::PmsMovie> {
    with(|s| s.ready.take())
}

/// Amber: the channel to tune again when the app is back on screen, and whether it was full screen
/// (the player, or a tune on its way there) rather than in the guide's box (`note_away`).
static AWAY: Mutex<Option<(String, bool)>> = Mutex::new(None);

/// Amber: the OS is taking the screen while a live channel plays or is being tuned (`live_playing`:
/// the player has a live session). A live stream cannot be parked and picked up later the way a
/// film is: PMS ends a live transcode it stops hearing about, and the restore then finds nothing
/// to load and leaves a black screen. So the caller ends the stream, and this remembers the
/// channel for [`take_away`]. A tune still in flight counts as full screen (that is where it was
/// going). False when there is nothing live to remember.
pub(crate) fn note_away(live_playing: bool, full_screen: bool) -> bool {
    let away = with(|s| match (&s.tuning, &s.playing) {
        (Some(c), _) => Some((c.clone(), true)),
        (None, Some((c, _))) if live_playing => Some((c.clone(), full_screen)),
        _ => None,
    });
    let Some(away) = away else { return false };
    plx_base::eventlog::log(&format!("livetv: background - ending channel {} ({}); tuned again on return",
        away.0, if away.1 { "full screen" } else { "in the guide's box" }));
    *AWAY.lock().unwrap_or_else(|e| e.into_inner()) = Some(away);
    true
}

/// Amber: the channel [`note_away`] remembered, once, when the app is back on screen.
pub(crate) fn take_away() -> Option<(String, bool)> {
    AWAY.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Amber: back on screen after [`note_away`]: tune `channel` again. A session that was tuned while
/// the app was away is dropped (it may have been ended by the server since), unless the tune is still
/// in flight, which then lands as usual. If the tune fails the guide stays, with its failure note.
pub(crate) fn tune_after_away(channel: String) {
    if with(|s| { s.ready = None; s.tuning.is_some() }) { return; }
    plx_base::eventlog::log(&format!("livetv: back on screen - tuning channel {channel} again"));
    tune(channel);
}

/// The guide load must wait for a server: the app ticks Live TV from its first frame, before the
/// QR sign-in on a fresh install (and between a profile switch revoking the server and the new
/// one landing). A load started then panicked its thread on `plex::client()` with the load still
/// marked in flight, so no load ever started again and the sidebar never offered Live TV.
#[cfg(test)]
mod no_server_tests {
    use super::*;

    #[test]
    fn a_tick_before_sign_in_leaves_the_load_due() {
        let _g = plx_base::testlock::serial();
        plx_plex::plex::reset_servers_for_test();
        with(|s| { s.loading = false; s.loaded_at = 0; });
        tick(1_800_000_000, false);
        assert!(!with(|s| s.loading), "a load began with no server to ask, so none will ever begin again");
        assert_eq!(with(|s| s.loaded_at), 0, "the first load is still due once a server is installed");
    }
}

#[cfg(test)]
mod asked_tests {
    use super::*;

    #[test]
    fn a_channel_is_found_by_its_id_on_its_own_dvr() {
        let dvr = LiveDvr { key: "18".into(), epg: "e".into(), mappings: Vec::new() };
        let ch = |id: &str| LiveChannel { id: id.into(), number: "7".into(), ..Default::default() };
        let all = [ch("102"), ch("ABC/News"), ch("50%25")];
        let at = |key: &str| find_channel(key, Some(&dvr), &all, true);
        assert_eq!(at("/livetv/dvrs/18/channels/102"), ChannelAt::Here("102".into()));
        assert_eq!(at("/livetv/dvrs/18/channels/ABC%2FNews"), ChannelAt::Here("ABC/News".into()));
        assert_eq!(at("/livetv/dvrs/18/channels/ABC/News"), ChannelAt::Here("ABC/News".into()), "decoded on the way");
        assert_eq!(at("/livetv/dvrs/18/channels/50%25"), ChannelAt::Here("50%25".into()), "an id that looks encoded");
        assert_eq!(at("/livetv/dvrs/18/channels/7"), ChannelAt::Unknown, "its number is not its id");
        assert_eq!(at("/livetv/dvrs/19/channels/102"), ChannelAt::Unknown, "another DVR's");
        // the last run's copy can say where a channel is, not that there is none
        assert_eq!(find_channel("/livetv/dvrs/18/channels/102", Some(&dvr), &all, false), ChannelAt::Here("102".into()));
        assert_eq!(find_channel("/livetv/dvrs/18/channels/103", Some(&dvr), &all, false), ChannelAt::Wait);
        assert_eq!(find_channel("/livetv/dvrs/18/channels/102", None, &[], false), ChannelAt::Wait);
        assert_eq!(find_channel("/livetv/dvrs/18/channels/102", None, &[], true), ChannelAt::Unknown);
    }
}

#[cfg(test)]
mod away_tests {
    use super::*;

    fn set(tuning: Option<&str>, playing: Option<&str>) {
        with(|s| {
            s.tuning = tuning.map(str::to_string);
            s.playing = playing.map(|c| (c.to_string(), 0));
        });
        let _ = take_away();
    }

    #[test]
    fn what_going_away_remembers() {
        let _g = plx_base::testlock::serial();
        set(None, Some("102"));
        assert!(note_away(true, true));
        assert_eq!(take_away(), Some(("102".into(), true)), "full screen");
        assert_eq!(take_away(), None, "once");
        assert!(note_away(true, false));
        assert_eq!(take_away(), Some(("102".into(), false)), "in the guide's box");
        assert!(!note_away(false, true), "a channel played earlier but not now is not remembered");
        assert_eq!(take_away(), None);
        set(Some("7"), Some("102"));
        assert!(note_away(false, false));
        assert_eq!(take_away(), Some(("7".into(), true)), "a tune in flight was going full screen");
        set(None, None);
    }
}

/// Amber: while a live channel plays, keep its title on what is airing. A channel runs on from one
/// programme to the next and the session does not tell the player; the guide does. When the airing
/// on now is not the one the title was last set from, the HUD's title becomes "<channel> · <show>"
/// and its context line the episode's title (or the airing's facts). Cheap: a lookup a frame,
/// a write only when the airing changes.
pub(crate) fn retitle(ps: &mut plx_media::route::PlaybackSession, now: i64) {
    let Some((rk, _)) = plx_media::route::timeline_identity() else { return };
    if !rk.starts_with("/livetv/sessions/") { return; }
    let change = with(|s| {
        let (channel, _shown) = s.playing.clone()?;
        let p = s.grid.iter().find(|p| p.channel == channel && p.begins <= now && now < p.ends)?;
        // (not gated on the airing alone: a new channel's playback sets its own title after the tune, so what the
        // HUD shows is compared with what the guide says every frame, and rewritten when they differ)
        s.playing = Some((channel.clone(), p.begins));
        let name = s.channels.iter().find(|c| c.id == channel).map(|c| c.title.clone()).unwrap_or_default();
        let title = if name.is_empty() { p.title.clone() } else { format!("{name} \u{b7} {}", p.title) };
        let ctx = if p.subtitle.is_empty() { meta_of(p) } else { p.subtitle.clone() };
        let ctx = with_next(ctx, s.grid.iter().filter(|n| n.channel == channel && n.begins >= p.ends)
            .min_by_key(|n| n.begins).map(|n| n.title.as_str()));
        Some((title, ctx))
    });
    if let Some((title, ctx)) = change {
        let (cur_t, cur_c) = unsafe {
            (std::ffi::CStr::from_ptr(plx_media::route::title_cptr(ps)).to_string_lossy().into_owned(),
             std::ffi::CStr::from_ptr(plx_media::route::ctxline_cptr(ps)).to_string_lossy().into_owned())
        };
        // what was last written, as wanted and as the buffers keep it (cut to their size): a long title is not
        // rewritten every frame for not reading back whole
        static WROTE: Mutex<Option<(String, String, String, String)>> = Mutex::new(None);
        let kept = WROTE.lock().ok().and_then(|w| w.clone())
            .is_some_and(|(t, c, bt, bc)| t == title && c == ctx && bt == cur_t && bc == cur_c);
        if !kept && (cur_t != title || cur_c != ctx) {
            static LOGGED: Mutex<String> = Mutex::new(String::new());
            if let Ok(mut l) = LOGGED.lock() {
                if *l != title { plx_base::eventlog::log(&format!("livetv: now airing - {title}")); *l = title.clone(); }
            }
            plx_media::route::retitle(ps, &title, &ctx);
            let (bt, bc) = unsafe {
                (std::ffi::CStr::from_ptr(plx_media::route::title_cptr(ps)).to_string_lossy().into_owned(),
                 std::ffi::CStr::from_ptr(plx_media::route::ctxline_cptr(ps)).to_string_lossy().into_owned())
            };
            if let Ok(mut w) = WROTE.lock() { *w = Some((title, ctx, bt, bc)); }
        }
    }
}

/// Amber: the in-player descriptor (`plx_data::metadata::NowPlaying`, what the HUD's title, S/E kicker and Info
/// card read) for the airing the guide says is on now, or `None` when `current` already describes it. A live
/// session's descriptor is built ONCE, from the airing the tune began in, and the HUD prefers it to the title
/// buffers `retitle` keeps: left alone it names the first programme for as long as the channel plays.
pub(crate) fn airing_descriptor(
    current: Option<&plx_data::metadata::NowPlaying>,
    p: &LiveProgramme,
) -> Option<plx_data::metadata::NowPlaying> {
    use plx_data::metadata::NowPlaying;
    let episode = !p.subtitle.is_empty();
    let np = NowPlaying {
        is_episode: episode,
        is_real_episode: episode,
        is_movie: !episode,
        title: p.title.clone(),
        ep_title: p.subtitle.clone(),
        season: if episode { i64::from(p.season) } else { 0 },
        index: if episode { i64::from(p.episode) } else { 0 },
        summary: p.summary.clone(),
        year: i64::from(p.year),
        dur_ms: (p.ends - p.begins).max(0) * 1000,
        rating: p.rating.clone(),
        thumb: if !episode && !p.art.is_empty() { p.art.clone() } else { p.thumb.clone() },
        detail_rk: current.map(|c| c.detail_rk.clone()).unwrap_or_default(),
    };
    let same = current.is_some_and(|c| {
        c.is_real_episode == np.is_real_episode && c.title == np.title && c.ep_title == np.ep_title
            && c.season == np.season && c.index == np.index
    });
    (!same).then_some(np)
}

/// Amber: the airing on now on the live channel that plays, or `None` when no live session plays or the guide has
/// no airing for it.
pub(crate) fn airing_now(now: i64) -> Option<LiveProgramme> {
    let (rk, _) = plx_media::route::timeline_identity()?;
    if !rk.starts_with("/livetv/sessions/") { return None; }
    with(|s| {
        let (channel, _) = s.playing.clone()?;
        s.grid.iter().find(|p| p.channel == channel && p.begins <= now && now < p.ends).cloned()
    })
}

#[cfg(test)]
mod airing_descriptor_tests {
    use super::airing_descriptor;
    use plx_data::metadata::NowPlaying;
    use plx_plex::plex::livetv::LiveProgramme;

    fn episode(title: &str, sub: &str, season: i32, ep: i32, begins: i64) -> LiveProgramme {
        LiveProgramme {
            channel: "c".into(), begins, ends: begins + 1320, title: title.into(), subtitle: sub.into(),
            season, episode: ep, year: 2015, summary: format!("{sub} summary"), rating: "TV-14".into(),
            thumb: format!("/thumb/{ep}"), ..Default::default()
        }
    }

    fn held(p: &LiveProgramme, detail_rk: &str) -> NowPlaying {
        NowPlaying {
            is_episode: true, is_real_episode: true, is_movie: false, title: p.title.clone(),
            ep_title: p.subtitle.clone(), season: i64::from(p.season), index: i64::from(p.episode),
            summary: p.summary.clone(), year: i64::from(p.year), dur_ms: (p.ends - p.begins) * 1000,
            rating: p.rating.clone(), thumb: p.thumb.clone(), detail_rk: detail_rk.into(),
        }
    }

    #[test]
    fn the_next_episode_replaces_the_one_the_tune_began_in() {
        let first = episode("Brooklyn Nine-Nine", "Pilot", 1, 1, 1000);
        let second = episode("Brooklyn Nine-Nine", "The Tagger", 1, 2, 2320);
        let np = airing_descriptor(Some(&held(&first, "show-1")), &second)
            .expect("the HUD still names the first episode once the second is on");
        assert!(np.is_real_episode && !np.is_movie);
        assert_eq!((np.title.as_str(), np.ep_title.as_str()), ("Brooklyn Nine-Nine", "The Tagger"));
        assert_eq!((np.season, np.index), (1, 2));
        assert_eq!(np.summary, "The Tagger summary");
        assert_eq!(np.thumb, "/thumb/2");
        assert_eq!(np.dur_ms, 1_320_000);
    }

    #[test]
    fn a_new_show_on_the_same_channel_replaces_it_too() {
        let first = episode("Community", "Pilot", 1, 1, 1000);
        let next = episode("Frasier", "The Good Son", 1, 1, 2320);
        let np = airing_descriptor(Some(&held(&first, "")), &next).expect("a new show");
        assert_eq!((np.title.as_str(), np.ep_title.as_str()), ("Frasier", "The Good Son"));
    }

    #[test]
    fn an_airing_the_descriptor_already_describes_changes_nothing() {
        let p = episode("Community", "Pilot", 1, 1, 1000);
        assert!(airing_descriptor(Some(&held(&p, "show-1")), &p).is_none());
    }

    #[test]
    fn the_go_to_target_the_server_gave_the_session_is_kept() {
        let first = episode("Community", "Pilot", 1, 1, 1000);
        let second = episode("Community", "Spanish 101", 1, 2, 2320);
        let np = airing_descriptor(Some(&held(&first, "show-1")), &second).expect("changed");
        assert_eq!(np.detail_rk, "show-1");
    }

    #[test]
    fn a_film_after_an_episode_is_a_movie_not_an_episode() {
        let first = episode("Community", "Pilot", 1, 1, 1000);
        let film = LiveProgramme {
            channel: "c".into(), begins: 2320, ends: 2320 + 7200, title: "Heat".into(), year: 1995,
            summary: "A heist".into(), art: "/art/heat".into(), ..Default::default()
        };
        let np = airing_descriptor(Some(&held(&first, "show-1")), &film).expect("a film follows");
        assert!(np.is_movie && !np.is_real_episode && !np.is_episode);
        assert_eq!((np.title.as_str(), np.ep_title.as_str(), np.season, np.index), ("Heat", "", 0, 0));
        assert_eq!(np.thumb, "/art/heat", "a film shows its landscape art");
    }

    #[test]
    fn with_no_descriptor_yet_the_airing_names_itself() {
        let p = episode("Community", "Pilot", 1, 1, 1000);
        assert!(airing_descriptor(None, &p).is_some());
    }
}

/// The programme the guide should open on, until its page takes it.
static OPEN_AT: Mutex<Option<(String, i64)>> = Mutex::new(None);
pub(crate) fn open_at(channel: String, begins: i64) {
    if let Ok(mut o) = OPEN_AT.lock() { *o = Some((channel, begins)); }
}
pub(crate) fn take_open_at() -> Option<(String, i64)> { OPEN_AT.lock().ok().and_then(|mut o| o.take()) }

/// When the guide last changed: with the minute, what [`search`] answers from.
pub(crate) fn loaded_at() -> i64 { with(|s| s.loaded_at) }

/// What the guide holds for `query`: on now, or beginning in the hours it covers.
pub(crate) fn search(query: &str, now: i64) -> Vec<plx_data::pms::PmsMovie> {
    let sid = plx_plex::plex::current_server();
    let clock = |at: i64| plx_platform::i18n::local_clock_time(at)
        .and_then(|hm| plx_platform::i18n::current().time_of_day(hm)).map(|t| t.replace('\u{202f}', " ")).unwrap_or_default();
    with(|s| find(query, &s.channels, &s.grid, now)).into_iter().map(|(c, p)| {
        let on = p.begins <= now;
        let when = if on { plx_ui::fmt::time_left((p.ends - now) * 1000) } else { clock(p.begins) };
        plx_data::pms::PmsMovie {
            sid,
            rk: format!("{}{}@{}", plx_data::pms::LIVE_KEY_PREFIX, c.id, p.begins),
            title: if p.subtitle.is_empty() { p.title.clone() } else { format!("{} \u{b7} {}", p.title, p.subtitle) },
            // the card's second line: when, and where. The time leads, as a long channel name would push it out of view
            show_title: [when.as_str(), c.title.as_str()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" \u{b7} "),
            thumb: if p.thumb.is_empty() { c.thumb.clone() } else { p.thumb },
            art: p.art,
            dur_ns: (p.ends - p.begins) * 1_000_000_000,
            resume_ms: if on { (now - p.begins) * 1000 } else { 0 },
            ..Default::default()
        }
    }).collect()
}

/// The channel and beginning a [`search`] card's key names.
pub(crate) fn search_key(rk: &str) -> Option<(&str, i64)> {
    let (channel, begins) = rk.strip_prefix(plx_data::pms::LIVE_KEY_PREFIX)?.rsplit_once('@')?;
    Some((channel, begins.parse().ok()?))
}

/// Pure: the airings that answer `query`, best match first and then soonest. A programme answers by its own name,
/// its episode's, or, while it is on, its channel's. One that is on a channel again and again is named once there,
/// the next time it is on.
fn find(query: &str, channels: &[LiveChannel], grid: &[LiveProgramme], now: i64) -> Vec<(LiveChannel, LiveProgramme)> {
    const MOST: usize = 12;
    let name = |text: &str| plx_data::search::name_match(query, text);
    let channel_hits: Vec<Option<u8>> = channels.iter().map(|c| name(&c.title)).collect();
    let mut found: Vec<(u8, i64, usize, &LiveProgramme)> = grid.iter().filter(|p| p.ends > now).filter_map(|p| {
        let at = channels.iter().position(|c| c.id == p.channel)?;
        let by_channel = channel_hits[at].filter(|_| p.begins <= now);
        let score = [name(&p.title), name(&p.subtitle), by_channel].into_iter().flatten().min()?;
        Some((score, p.begins, at, p))
    }).collect();
    found.sort_by_key(|(score, begins, at, _)| (*score, *begins, *at));
    let mut seen: Vec<(usize, &str)> = Vec::new();
    found.retain(|(_, _, at, p)| {
        let key = (*at, p.title.as_str());
        let new = !seen.contains(&key);
        if new { seen.push(key); }
        new
    });
    found.truncate(MOST);
    found.into_iter().map(|(_, _, at, p)| (channels[at].clone(), p.clone())).collect()
}

#[cfg(test)]
mod search_tests {
    use super::*;
    fn channel(id: &str, title: &str) -> LiveChannel { LiveChannel { id: id.into(), title: title.into(), ..Default::default() } }
    fn airing(channel: &str, title: &str, sub: &str, begins: i64) -> LiveProgramme {
        LiveProgramme { channel: channel.into(), title: title.into(), subtitle: sub.into(), begins, ends: begins + 30, ..Default::default() }
    }
    fn names(query: &str, now: i64) -> Vec<String> {
        let channels = [channel("a", "Nine"), channel("b", "7mate")];
        let grid = [airing("a", "Nine News", "", 0), airing("a", "The Simpsons", "Bart Sells His Soul", 30), airing("a", "The Simpsons", "Homer Goes", 60),
            airing("b", "The Simpsons", "Bart Gets an F", 0), airing("b", "Late News", "", 60), airing("gone", "The Simpsons", "", 0)];
        find(query, &channels, &grid, now).into_iter().map(|(c, p)| format!("{}@{}:{}", p.title, c.title, p.begins)).collect()
    }
    #[test]
    fn a_programme_is_found_on_every_channel_once_the_next_time_it_is_on() {
        assert_eq!(names("simpsons", 10), ["The Simpsons@7mate:0", "The Simpsons@Nine:30"]);
        assert_eq!(names("simpsons", 40), ["The Simpsons@Nine:30"], "what has finished is no answer");
    }
    #[test]
    fn a_channel_answers_with_what_is_on_it_now_and_an_episode_by_its_own_name() {
        assert_eq!(names("7mate", 10), ["The Simpsons@7mate:0"]);
        assert_eq!(names("homer goes", 10), ["The Simpsons@Nine:60"]);
        assert_eq!(names("news", 10), ["Nine News@Nine:0", "Late News@7mate:60"]);
        assert!(names("zz", 10).is_empty());
    }
    #[test]
    fn a_cards_key_names_its_channel_and_beginning() {
        assert_eq!(search_key("livetv:C32.197.ersatztv.org@1700000000"), Some(("C32.197.ersatztv.org", 1_700_000_000)));
        assert_eq!(search_key("livetv:9"), None);
    }
}

/// Amber: what is airing now on each channel, as Home's "On Now" row (`plx_data::pms::set_live_row`).
/// Called every frame; the data layer ignores a list equal to the one it holds.
pub(crate) fn publish_on_now(now: i64) {
    static LAST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);
    let recent_ids = plx_data::layout::get().recent_channels;
    let recent_hash = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        recent_ids.hash(&mut h);
        (h.finish() >> 40) as i64
    };
    let stamp = (now / 30 + i64::from(generation()) * 1_000_000_007) ^ recent_hash.wrapping_mul(17_000_000_000_000);
    if LAST.swap(stamp, Ordering::Relaxed) == stamp { return; }
    let sid = plx_plex::plex::current_server();
    // every channel's airing now, with whether it is a film (no episode, a year) or an episode
    let cards: Vec<(bool, plx_data::pms::PmsMovie)> = with(|s| {
        s.channels.iter().filter_map(|c| {
            let p = s.grid.iter().find(|p| p.channel == c.id && p.begins <= now && now < p.ends)?;
            let film = p.season == 0 && p.episode == 0 && p.subtitle.is_empty() && p.year > 0;
            Some((film, plx_data::pms::PmsMovie {
                sid,
                rk: format!("{}{}", plx_data::pms::LIVE_KEY_PREFIX, c.id),
                title: if p.subtitle.is_empty() { p.title.clone() } else { format!("{} \u{b7} {}", p.title, p.subtitle) },
                summary: p.summary.clone(),
                year: p.year,
                rating: p.rating.clone(),
                thumb: if p.thumb.is_empty() { c.thumb.clone() } else { p.thumb.clone() },
                art: p.art.clone(),
                dur_ns: (p.ends - p.begins) * 1_000_000_000,
                // how far in it is, so the card reads the time left and wears a progress bar
                resume_ms: (now - p.begins).max(0) * 1000,
                ..Default::default()
            }))
        }).collect()
    });
    let mut extra = split_on_now(&cards);
    // Recent Channels: what is on each channel the viewer last tuned, the channel's logo as the card
    let recent: Vec<plx_data::pms::PmsMovie> = with(|s| {
        recent_ids.iter().filter_map(|id| {
            let c = s.channels.iter().find(|c| c.id == *id)?;
            let p = s.grid.iter().find(|p| p.channel == c.id && p.begins <= now && now < p.ends)
                .or_else(|| s.grid.iter().filter(|p| p.channel == c.id && p.begins > now).min_by_key(|p| p.begins))?;
            Some(plx_data::pms::PmsMovie {
                sid,
                rk: format!("{}{}", plx_data::pms::LIVE_KEY_PREFIX, c.id),
                title: if p.subtitle.is_empty() { p.title.clone() } else { format!("{} \u{b7} {}", p.title, p.subtitle) },
                summary: p.summary.clone(),
                year: p.year,
                rating: p.rating.clone(),
                thumb: if c.thumb.is_empty() { p.thumb.clone() } else { c.thumb.clone() },
                art: p.art.clone(),
                dur_ns: (p.ends - p.begins) * 1_000_000_000,
                // how far in it is, so the card reads the time left and wears a progress bar
                resume_ms: (now - p.begins).max(0) * 1000,
                ..Default::default()
            })
        }).collect()
    });
    if !recent.is_empty() {
        extra.insert(0, (plx_data::pms::LIVE_RECENT_ID.to_string(), "Recent Channels".to_string(), recent));
    }
    plx_data::pms::set_live_row(cards.into_iter().map(|(_, m)| m).collect());
    plx_data::pms::set_live_extra(extra);
}

/// Pure: the "Movies On Now" and "Shows On Now" rows out of what airs now (`film` marks a film).
/// A row needs two cards, and a row that would only repeat On Now whole is left out.
pub(crate) fn split_on_now(cards: &[(bool, plx_data::pms::PmsMovie)]) -> Vec<(String, String, Vec<plx_data::pms::PmsMovie>)> {
    let pick = |want: bool| cards.iter().filter(|(film, _)| *film == want).map(|(_, m)| m.clone()).collect::<Vec<_>>();
    let mut out = Vec::new();
    for (id, title, items) in [
        (plx_data::pms::LIVE_MOVIES_ID, "Movies On Now \u{b7} Live TV", pick(true)),
        (plx_data::pms::LIVE_SHOWS_ID, "Shows On Now \u{b7} Live TV", pick(false)),
    ] {
        if items.len() >= 2 && items.len() < cards.len() {
            out.push((id.to_string(), title.to_string(), items));
        }
    }
    out
}

#[cfg(test)]
mod split_tests {
    use super::split_on_now;
    use plx_data::pms::PmsMovie;
    fn card(film: bool, n: u32) -> (bool, PmsMovie) {
        (film, PmsMovie { rk: format!("livetv:{n}"), title: format!("t{n}"), ..Default::default() })
    }
    #[test]
    fn splits_films_from_shows() {
        let cards = [card(true, 1), card(false, 2), card(true, 3), card(false, 4), card(false, 5)];
        let rows = split_on_now(&cards);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].2.len(), 2, "two films");
        assert_eq!(rows[1].2.len(), 3, "three shows");
    }
    #[test]
    fn a_lone_card_or_a_whole_repeat_is_no_row() {
        assert!(split_on_now(&[card(true, 1), card(false, 2), card(false, 3)]).iter().all(|r| r.2.len() >= 2));
        assert!(split_on_now(&[card(false, 1), card(false, 2)]).is_empty(), "all shows: it would repeat On Now");
        assert!(split_on_now(&[card(true, 1), card(false, 2)]).is_empty(), "one each: no row of one");
    }
}

/// Amber: keep a playing live session alive. PMS ends a live transcode it hears nothing about for
/// about three minutes (measured: the stream closed at 184 s and 188 s and its reopen was a 400).
/// Plex Web pings the transcoder through playback; this does the same every 20 s while the player
/// is on a `/livetv/sessions/` item, and logs every answer.
pub(crate) fn keepalive(now_ms: u64) {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Some((rk, session)) = plx_media::route::timeline_identity() else { return };
    if !rk.starts_with("/livetv/sessions/") { return; }
    let last = LAST.load(Ordering::Relaxed);
    if last != 0 && now_ms.saturating_sub(last) < 20_000 { return; }
    if BUSY.swap(true, Ordering::AcqRel) { return; }
    LAST.store(now_ms.max(1), Ordering::Relaxed);
    let encoder = plx_media::route::active_encoder_session();
    let client = plx_plex::plex::client();
    let spawned = std::thread::Builder::new().name("livetv-keepalive".into()).spawn(move || {
        let ping = |id: &str| client.transcode_session_present(id);
        let a = if encoder.is_empty() { None } else { ping(&encoder) };
        let b = if session.is_empty() || session == encoder { None } else { ping(&session) };
        plx_base::eventlog::log(&format!(
            "livetv: keepalive encoder={} -> {:?} session={} -> {:?}",
            short(&encoder), a, short(&session), b));
        BUSY.store(false, Ordering::Release);
    });
    if spawned.is_err() { BUSY.store(false, Ordering::Release); }
}

/// The HUD's context line with what airs next on the channel appended.
fn with_next(ctx: String, next: Option<&str>) -> String {
    match next.filter(|t| !t.is_empty()) {
        Some(t) if ctx.is_empty() => format!("Next: {t}"),
        Some(t) => format!("{ctx}  \u{b7}  Next: {t}"),
        None => ctx,
    }
}

/// Pure: the channel `dir` steps (+1 next, -1 previous) from `cur` in `ids`, wrapping at the ends.
/// `None` when `cur` is not among them or there is nowhere else to go.
pub(crate) fn step_channel(ids: &[String], cur: &str, dir: i32) -> Option<usize> {
    if ids.len() < 2 { return None; }
    let i = ids.iter().position(|c| c == cur)?;
    let n = ids.len() as i32;
    Some((i as i32 + dir.signum()).rem_euclid(n) as usize)
}

/// Amber: is the playing video in the guide's box right now? (Kept here so a new playback can start from the full
/// screen: the bind sets its own window, and a late "put it back" would meet it half-made.)
static BOXED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Record that the video is in the box (`on`) or not; true when that is a change.
pub(crate) fn note_boxed(on: bool) -> bool {
    BOXED.swap(on, std::sync::atomic::Ordering::Relaxed) != on
}

/// A new playback starts from the full screen; forget the box without touching the window.
pub(crate) fn forget_box() {
    BOXED.store(false, std::sync::atomic::Ordering::Relaxed);
}

/// Is a live session what the player has now?
pub(crate) fn playing_live() -> bool {
    plx_media::route::timeline_identity().is_some_and(|(rk, _)| rk.starts_with("/livetv/sessions/"))
}

/// Amber: the wall-clock moment (ms) the playing live session's position 0 stands for, by playback
/// generation. Taken the first time the session reports a position, when it plays at the live edge.
static ANCHOR: Mutex<Option<(u32, i64)>> = Mutex::new(None);

/// Amber: the HUD's playbar for a live channel: where the picture is in the programme it shows and
/// that programme's length, both in ns, and the programme's end (unix seconds). `playback` is the
/// session's generation and `playpos_ns` its position; `None` before it reports one or with no
/// airing in the guide for that moment.
pub(crate) fn programme_bar(playback: u32, playpos_ns: i64, now_ms: i64) -> Option<(i64, i64, i64)> {
    if playpos_ns <= 0 { return None; }
    let zero_ms = {
        let mut anchor = ANCHOR.lock().unwrap_or_else(|e| e.into_inner());
        match *anchor {
            Some((id, at)) if id == playback => at,
            _ => {
                let at = now_ms - playpos_ns / 1_000_000;
                *anchor = Some((playback, at));
                at
            }
        }
    };
    let watched_s = (zero_ms + playpos_ns / 1_000_000) / 1000;
    let (begins, ends) = with(|s| {
        let (channel, _) = s.playing.as_ref()?;
        s.grid.iter().find(|p| p.channel == *channel && p.begins <= watched_s && watched_s < p.ends)
            .map(|p| (p.begins, p.ends))
    })?;
    let (pos, dur) = bar_of(begins, ends, zero_ms + playpos_ns / 1_000_000);
    Some((pos, dur, ends))
}

/// Pure: a programme airing `begins..ends` (unix seconds) watched at `watched_ms` as a playbar
/// `(position, length)` in ns, the position held inside the programme.
fn bar_of(begins: i64, ends: i64, watched_ms: i64) -> (i64, i64) {
    let dur = (ends - begins).max(0) * 1_000_000_000;
    let pos = ((watched_ms - begins * 1000) * 1_000_000).clamp(0, dur);
    (pos, dur)
}

#[cfg(test)]
mod bar_tests {
    #[test]
    fn a_programme_half_watched_is_half_a_bar() {
        // a 30-minute show that began at 1000 s, watched 15 minutes in
        let (pos, dur) = super::bar_of(1000, 2800, (1000 + 900) * 1000);
        assert_eq!((pos, dur), (900 * 1_000_000_000, 1800 * 1_000_000_000));
        assert_eq!(super::bar_of(1000, 2800, 500 * 1000).0, 0, "held at the start");
        assert_eq!(super::bar_of(1000, 2800, 9_000 * 1000).0, dur, "held at the end");
    }
}

/// Amber: CH+ / CH- while a live channel plays - tune the next or previous channel that has an
/// airing now, in the guide's order, wrapping. The tune replaces the playing session when it lands
/// (`take_ready`); the tuning screen names the channel meanwhile. True when a change was started
/// or one is already in flight.
pub(crate) fn change_channel(dir: i32, now: i64) -> bool {
    if !playing_live() { return false; }
    let target = with(|s| {
        if s.tuning.is_some() { return Some(None); }
        let (cur, _) = s.playing.clone()?;
        let ids: Vec<String> = s.channels.iter()
            .filter(|c| s.grid.iter().any(|p| p.channel == c.id && p.begins <= now && now < p.ends))
            .map(|c| c.id.clone()).collect();
        let i = step_channel(&ids, &cur, dir)?;
        Some(Some(ids[i].clone()))
    });
    match target {
        Some(None) => true,
        Some(Some(channel)) => {
            plx_base::eventlog::log(&format!("livetv: channel {} -> {channel}", if dir > 0 { "up" } else { "down" }));
            tune(channel);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod channel_tests {
    use super::{step_channel, with_next};
    fn ids(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }
    #[test]
    fn steps_and_wraps() {
        let c = ids(&["a", "b", "c"]);
        assert_eq!(step_channel(&c, "a", 1), Some(1));
        assert_eq!(step_channel(&c, "c", 1), Some(0));
        assert_eq!(step_channel(&c, "a", -1), Some(2));
    }
    #[test]
    fn nowhere_to_go() {
        assert_eq!(step_channel(&ids(&["a"]), "a", 1), None);
        assert_eq!(step_channel(&ids(&["a", "b"]), "z", 1), None);
    }
    #[test]
    fn next_joins_the_context_line() {
        assert_eq!(with_next("S1 E2".into(), Some("News")), "S1 E2  \u{b7}  Next: News");
        assert_eq!(with_next(String::new(), Some("News")), "Next: News");
        assert_eq!(with_next("S1 E2".into(), None), "S1 E2");
    }
}

/// Pure: the Recordings view's lines - series, episodes and films by rule, then what is scheduled.
pub(crate) fn build_recs(rules: &[LiveRule], scheduled: &[LiveScheduled]) -> Vec<plx_screens::livetv::LiveRec> {
    use plx_screens::livetv::LiveRec;
    let kind = |r: &LiveRule| rec_kind(r.kind);
    let mut out: Vec<LiveRec> = Vec::new();
    for want in [RecKind::Series, RecKind::Film, RecKind::Episode] {
        out.extend(rules.iter().filter(|r| kind(r) == want).map(|r| LiveRec {
            id: r.id.clone(), kind: want, title: r.title.clone(), detail: r.detail.clone(), begins: 0,
            guid: r.guid.clone(), show: if want == RecKind::Episode { r.show.clone() } else { r.guid.clone() }, thumb: r.thumb.clone(), ..Default::default()
        }));
    }
    out.extend(scheduled.iter().map(|r| LiveRec {
        id: String::new(), kind: RecKind::Scheduled, title: r.title.clone(), detail: r.detail.clone(), begins: r.begins,
        guid: r.guid.clone(), rule: r.rule.clone(), thumb: r.thumb.clone(), channel: r.channel_title.clone(), ..Default::default()
    }));
    out
}

fn rec_kind(kind: i64) -> RecKind {
    match kind { 4 => RecKind::Episode, 1 => RecKind::Film, _ => RecKind::Series }
}

/// Pure: what the rule list left out and the guide knows - an episode's show, and a poster.
fn with_guide(mut recs: Vec<plx_screens::livetv::LiveRec>, grid: &[LiveProgramme]) -> Vec<plx_screens::livetv::LiveRec> {
    for r in recs.iter_mut().filter(|r| !r.guid.is_empty() && (r.thumb.is_empty() || (r.kind == RecKind::Episode && r.show.is_empty()))) {
        let Some(p) = grid.iter().find(|p| p.episode_guid == r.guid || p.record_guid == r.guid) else { continue };
        if r.thumb.is_empty() { r.thumb = p.thumb.clone(); }
        if r.kind == RecKind::Episode && r.show.is_empty() { r.show = p.record_guid.clone(); }
    }
    recs
}

/// Pure: the recording page's form - the server's settings, holding a rule's own values where there is one, the
/// libraries it can save to, and the coming airings with the ones already lined up marked.
fn form_of(o: &Offer, rules: &[LiveRule], scheduled: &[LiveScheduled], channels: &[LiveChannel]) -> RecordForm {
    let choices = o.templates.iter().map(|t| {
        let kind = rec_kind(t.kind);
        let guid = if kind == RecKind::Series { &o.show } else { &o.episode };
        let rule = rules.iter().find(|r| !guid.is_empty() && r.guid == *guid);
        let mut options: Vec<RecordOption> = t.settings.iter().filter_map(|st| {
            let value = match rule {
                // a rule's setting the server did not tell is not shown with the default in its place
                Some(r) => r.settings.iter().find(|x| x.id == st.id)?.value.clone(),
                None => st.value.clone(),
            };
            Some(RecordOption { id: st.id.clone(), value, choices: st.choices.clone() })
        }).collect();
        let films = kind == RecKind::Film;
        let libraries: Vec<(String, String)> = o.libraries.iter().filter(|l| l.0 == films).map(|l| (l.1.clone(), l.2.clone())).collect();
        // one library is no choice
        if rule.is_none() && libraries.len() > 1 {
            options.push(RecordOption { id: LIBRARY.into(), value: t.section.to_string(), choices: libraries });
        }
        RecordChoice { kind, options }
    }).collect();
    let airings = o.airings.iter().map(|p| RecordAiring {
        begins: p.begins,
        title: match (p.season, p.episode) {
            (0, 0) => if p.subtitle.is_empty() { p.title.clone() } else { p.subtitle.clone() },
            (s, e) => [format!("S{s} E{e}"), p.subtitle.clone()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("  "),
        },
        channel: p.channel.clone(),
        channel_title: channels.iter().find(|c| c.id == p.channel).map(|c| c.title.clone()).unwrap_or_default(),
        thumb: p.thumb.clone(),
        scheduled: scheduled.iter().any(|x| x.begins == p.begins && (x.guid.is_empty() || x.guid == p.episode_guid)),
    }).collect();
    RecordForm { show: o.show.clone(), episode: o.episode.clone(), choices, airings }
}

/// How far ahead the recording page lists a show's airings.
const AIRINGS_AHEAD: i64 = 7 * 86_400;

/// Amber: the recording page opened: read what the server offers for the programme. Reads only.
pub(crate) fn open_record(show: String, episode: String) {
    let Some(client) = plx_plex::plex::client_opt() else { return };
    let guid = if episode.is_empty() { show.clone() } else { episode.clone() };
    // a film has no further airings to list
    let series = (!show.is_empty() && show != episode).then(|| show.clone());
    let epg = with(|s| {
        s.offer = Some(Offer { show: show.clone(), episode: episode.clone(), ..Default::default() });
        s.recorded = s.recorded.wrapping_add(1);
        s.dvr.as_ref().map(|d| d.epg.clone())
    });
    let land = move |f: &mut dyn FnMut(&mut Offer)| with(|s| {
        // an answer for a page that was left since is nobody's
        if let Some(o) = s.offer.as_mut().filter(|o| o.show == show && o.episode == episode) {
            f(o);
            s.recorded = s.recorded.wrapping_add(1);
        }
    });
    let _ = std::thread::Builder::new().name("livetv-record".into()).spawn(move || {
        let templates = client.livetv_templates(&guid);
        if templates.is_none() { plx_base::eventlog::log("livetv: no recording options from the server"); }
        let libraries = client.sections().map(|c| c.directory.into_iter().filter_map(|d| {
            matches!(d.kind.as_str(), "movie" | "show").then(|| (d.kind == "movie", d.key, d.title))
        }).collect::<Vec<_>>()).unwrap_or_default();
        reload_rules(client);
        land(&mut |o| {
            o.templates = templates.clone().unwrap_or_default();
            o.libraries = libraries.clone();
            o.landed = true;
        });
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        if let (Some(epg), Some(series)) = (epg, series) {
            let airings = client.livetv_show_airings(&epg, &series, now, now + AIRINGS_AHEAD).unwrap_or_default();
            land(&mut |o| o.airings = airings.clone());
        }
    });
}

/// Run a write to the server's recordings off the frame thread, one at a time; `work` answers with the line to show.
fn recording_job(work: impl FnOnce(&plx_plex::plex::Client) -> String + Send + 'static) {
    let Some(client) = plx_plex::plex::client_opt() else { return };
    if with(|s| std::mem::replace(&mut s.recording, true)) {
        say("Still saving the last change", 4);
        return;
    }
    let spawned = std::thread::Builder::new().name("livetv-record".into()).spawn(move || {
        let note = work(client);
        reload_rules(client);
        with(|s| s.recording = false);
        say(&note, 6);
    });
    if spawned.is_err() { with(|s| s.recording = false); }
}

/// Pure: `template` with what was chosen on the recording page.
fn chosen(mut template: RecordTemplate, settings: &[(String, String)]) -> RecordTemplate {
    for (id, value) in settings {
        if id == LIBRARY { template.section = value.parse().unwrap_or(template.section); } else { template.set(id, value); }
    }
    template
}

/// Amber: record as set up on the recording page. WRITES to the server.
pub(crate) fn set_record(kind: RecKind, show: String, episode: String, title: String, settings: Vec<(String, String)>) {
    let guid = if kind == RecKind::Series { show.clone() } else { episode.clone() };
    let held = with(|s| s.offer.as_ref().filter(|o| o.show == show && o.episode == episode)
        .and_then(|o| o.templates.iter().find(|t| rec_kind(t.kind) == kind).cloned()));
    // the series covers the episode; the episode's own rule would only duplicate it
    let covered = with(|s| s.rules.iter().find(|r| kind == RecKind::Series && !episode.is_empty() && r.guid == episode).map(|r| r.id.clone()));
    recording_job(move |client| {
        let log = |m: &str| plx_base::eventlog::log(&format!("livetv: {m}"));
        // pressed before the page's own read answered: ask now
        let template = held.or_else(|| client.livetv_templates(&guid)?.into_iter().find(|t| rec_kind(t.kind) == kind));
        let made = template.ok_or_else(|| "the server doesn't offer it".to_owned()).and_then(|t| client.livetv_create(&chosen(t, &settings)));
        match made {
            Ok(id) => {
                log(&format!("recording rule {id} created with {} changed settings", settings.len()));
                if let Some(drop) = covered {
                    if let Err(why) = client.livetv_cancel(&drop) { log(&format!("episode rule {drop} not dropped - {why}")); }
                }
                match kind {
                    RecKind::Series => format!("Recording the series {title}"),
                    RecKind::Film => format!("Recording {title}"),
                    _ => format!("Recording this episode of {title}"),
                }
            }
            Err(why) => { log(&format!("record failed - {why}")); format!("Couldn't record: {why}") }
        }
    });
}

/// Amber: change one setting of a rule. WRITES to the server.
pub(crate) fn edit_rule(id: String, setting: String, value: String) {
    recording_job(move |client| match client.livetv_edit(&id, &[(setting.clone(), value)]) {
        Ok(()) => { plx_base::eventlog::log(&format!("livetv: recording rule {id} changed ({setting})")); "Saved".to_owned() }
        Err(why) => { plx_base::eventlog::log(&format!("livetv: change of rule {id} failed - {why}")); format!("Couldn't save: {why}") }
    });
}

/// Read the server's rules and what it has scheduled again.
fn reload_rules(client: &plx_plex::plex::Client) {
    let open = with(|s| s.offer.as_ref().map(|o| (o.show.clone(), o.episode.clone())));
    if let Some(mut rules) = client.livetv_rules() {
        // the list may leave a rule's settings out; the recording page needs those of the rule it shows
        for r in rules.iter_mut().filter(|r| r.settings.is_empty() && open.as_ref().is_some_and(|(show, ep)| r.guid == *show || r.guid == *ep)) {
            if let Some(full) = client.livetv_rule(&r.id) { r.settings = full.settings; }
        }
        with(|s| s.rules = rules);
    }
    if let Some(sched) = client.livetv_scheduled() { with(|s| s.scheduled = sched); }
    with(|s| s.recorded = s.recorded.wrapping_add(1));
}

/// Amber: end a rule from the Recordings view. WRITES to the server, off the frame thread.
pub(crate) fn cancel_rule(id: String) {
    if with(|s| std::mem::replace(&mut s.recording, true)) { return; }
    let name = with(|s| s.rules.iter().find(|r| r.id == id).map(|r| r.title.clone())).unwrap_or_default();
    let client = plx_plex::plex::client();
    let spawned = std::thread::Builder::new().name("livetv-record".into()).spawn(move || {
        let note = match client.livetv_cancel(&id) {
            Ok(()) => { plx_base::eventlog::log(&format!("livetv: recording rule {id} cancelled")); format!("Cancelled {name}") }
            Err(why) => { plx_base::eventlog::log(&format!("livetv: cancel of rule {id} failed - {why}")); format!("Couldn't cancel: {why}") }
        };
        reload_rules(&client);
        with(|s| s.recording = false);
        say(&note, 6);
    });
    if spawned.is_err() { with(|s| s.recording = false); }
}

/// What one press of REC does next, from the rules the server holds: `Add(guid)` makes a rule,
/// `Upgrade { add, drop }` makes the series rule and then drops the episode's, `Cancel(id)` ends one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RecordStep { Add(String), Upgrade { add: String, drop: String }, Cancel(String) }

/// Pure: an episode records on its own first, a second press makes it the series, a third cancels.
/// A film (`show == episode`) records and cancels. `rules` is `(rule id, guid)`.
pub(crate) fn next_record_step(rules: &[(String, String)], show: &str, episode: &str) -> RecordStep {
    let find = |g: &str| rules.iter().find(|(_, rg)| rg == g).map(|(id, _)| id.clone());
    if let Some(id) = find(show) { return RecordStep::Cancel(id); }
    if show != episode {
        if let Some(id) = find(episode) { return RecordStep::Upgrade { add: show.to_string(), drop: id }; }
    }
    RecordStep::Add(episode.to_string())
}

/// Amber: REC (or INFO) on a guide airing - record it, then its series, then stop. WRITES to the
/// server, off the frame thread; the guide shows the outcome as a passing note and the rules are
/// read again.
pub(crate) fn toggle_record(show: String, episode: String, title: String) {
    if show.is_empty() {
        say("Can't record this one", 5);
        return;
    }
    if with(|s| std::mem::replace(&mut s.recording, true)) { return; }
    let step = with(|s| {
        let rules: Vec<(String, String)> = s.rules.iter().map(|r| (r.id.clone(), r.guid.clone())).collect();
        next_record_step(&rules, &show, if episode.is_empty() { &show } else { &episode })
    });
    let client = plx_plex::plex::client();
    let spawned = std::thread::Builder::new().name("livetv-record".into()).spawn(move || {
        let name = if title.is_empty() { "it".to_string() } else { title };
        let log = |m: &str| plx_base::eventlog::log(&format!("livetv: {m}"));
        let note = match step {
            RecordStep::Cancel(id) => match client.livetv_cancel(&id) {
                Ok(()) => { log(&format!("recording rule {id} cancelled")); format!("Recording of {name} cancelled") }
                Err(why) => { log(&format!("cancel of rule {id} failed - {why}")); format!("Couldn't cancel: {why}") }
            },
            RecordStep::Add(guid) => match client.livetv_record(&guid) {
                Ok(id) => { log(&format!("recording rule {id} created")); if guid == show { format!("Recording {name}") } else { format!("Recording this episode of {name}") } }
                Err(why) => { log(&format!("record failed - {why}")); format!("Couldn't record: {why}") }
            },
            RecordStep::Upgrade { add, drop } => match client.livetv_record(&add) {
                Ok(id) => {
                    log(&format!("series rule {id} created"));
                    // the series covers the episode; the episode's own rule only duplicates it
                    if let Err(why) = client.livetv_cancel(&drop) { log(&format!("episode rule {drop} not dropped - {why}")); }
                    format!("Recording every episode of {name}")
                }
                Err(why) => { log(&format!("series record failed - {why}")); format!("Couldn't record the series: {why}") }
            },
        };
        reload_rules(&client);
        with(|s| s.recording = false);
        say(&note, 6);
    });
    if spawned.is_err() { with(|s| s.recording = false); }
}

#[cfg(test)]
mod record_tests {
    use super::{next_record_step, RecordStep};
    fn r(id: &str, g: &str) -> (String, String) { (id.into(), g.into()) }
    #[test]
    fn the_recordings_list_puts_series_first_and_the_schedule_last() {
        use plx_plex::plex::livetv::{LiveRule, LiveScheduled};
        use super::RecKind;
        let rule = |id: &str, kind: i64| LiveRule { id: id.into(), title: format!("t{id}"), kind, ..Default::default() };
        let sched = [LiveScheduled { title: "s".into(), begins: 5, ..Default::default() }];
        let l = super::build_recs(&[rule("1", 4), rule("2", 2), rule("3", 1)], &sched);
        let kinds: Vec<RecKind> = l.iter().map(|x| x.kind).collect();
        assert_eq!(kinds, [RecKind::Series, RecKind::Film, RecKind::Episode, RecKind::Scheduled]);
        assert_eq!(l[3].id, "", "a scheduled recording has no rule id to cancel");
    }
    fn offer() -> super::Offer {
        use plx_plex::plex::livetv::{LiveProgramme, RecordSetting, RecordTemplate};
        let st = |id: &str, value: &str| RecordSetting { id: id.into(), value: value.into(), ..Default::default() };
        let t = |kind, settings| RecordTemplate { kind, section: 3, settings, ..Default::default() };
        super::Offer {
            show: "show".into(), episode: "ep".into(), landed: true,
            templates: vec![t(4, vec![st("startOffsetMinutes", "0")]), t(2, vec![st("onlyNewAirings", "0"), st("startOffsetMinutes", "0")])],
            libraries: vec![(true, "1".into(), "Movies".into()), (false, "3".into(), "TV Shows".into()), (false, "4".into(), "Kids TV".into())],
            airings: vec![LiveProgramme { begins: 50, season: 4, episode: 5, subtitle: "Name".into(), episode_guid: "e5".into(), ..Default::default() },
                LiveProgramme { begins: 90, season: 4, episode: 5, subtitle: "Name".into(), episode_guid: "e5".into(), ..Default::default() }],
        }
    }
    #[test]
    fn the_form_offers_the_defaults_and_the_libraries_of_its_kind() {
        let f = super::form_of(&offer(), &[], &[], &[]);
        let series = &f.choices[1];
        assert_eq!(series.options.iter().map(|o| (o.id.as_str(), o.value.as_str())).collect::<Vec<_>>(),
            [("onlyNewAirings", "0"), ("startOffsetMinutes", "0"), (super::LIBRARY, "3")]);
        assert_eq!(series.options[2].choices, [("3".to_string(), "TV Shows".to_string()), ("4".into(), "Kids TV".into())]);
        assert_eq!(f.airings[0].title, "S4 E5  Name");
        assert!(!f.airings[0].scheduled);
    }
    #[test]
    fn the_form_of_a_rule_holds_the_rules_own_values() {
        use plx_plex::plex::livetv::{LiveRule, LiveScheduled, RecordSetting};
        let rule = LiveRule { id: "7".into(), guid: "show".into(), kind: 2,
            settings: vec![RecordSetting { id: "onlyNewAirings".into(), value: "1".into(), ..Default::default() }], ..Default::default() };
        let lined = LiveScheduled { begins: 50, guid: "e5".into(), rule: "7".into(), ..Default::default() };
        let f = super::form_of(&offer(), &[rule], &[lined], &[]);
        assert_eq!(f.choices[1].options.iter().map(|o| (o.id.as_str(), o.value.as_str())).collect::<Vec<_>>(), [("onlyNewAirings", "1")],
            "a setting the server did not tell is left out, and the library can no longer be chosen");
        assert_eq!(f.choices[0].options[0].value, "0", "the episode's own choice is untouched");
        assert_eq!(f.airings.iter().map(|a| a.scheduled).collect::<Vec<_>>(), [true, false], "only the airing that was lined up");
    }
    #[test]
    fn what_was_chosen_goes_into_the_request() {
        let t = super::chosen(offer().templates.remove(0), &[("startOffsetMinutes".into(), "5".into()), (super::LIBRARY.into(), "4".into())]);
        assert_eq!((t.section, t.prefs), (4, vec![("startOffsetMinutes".to_string(), "5".to_string())]));
    }
    #[test]
    fn the_guide_fills_in_an_episode_rules_show_and_poster() {
        use plx_plex::plex::livetv::{LiveProgramme, LiveRule};
        let rule = LiveRule { id: "7".into(), guid: "ep".into(), kind: 4, ..Default::default() };
        let grid = [LiveProgramme { episode_guid: "ep".into(), record_guid: "show".into(), thumb: "/t".into(), ..Default::default() }];
        let r = &super::with_guide(super::build_recs(&[rule], &[]), &grid)[0];
        assert_eq!((r.show.as_str(), r.thumb.as_str()), ("show", "/t"));
    }
    #[test]
    fn an_episode_steps_to_the_series_and_then_off() {
        assert_eq!(next_record_step(&[], "show", "ep"), RecordStep::Add("ep".into()));
        assert_eq!(next_record_step(&[r("1", "ep")], "show", "ep"), RecordStep::Upgrade { add: "show".into(), drop: "1".into() });
        assert_eq!(next_record_step(&[r("2", "show")], "show", "ep"), RecordStep::Cancel("2".into()));
        // both held (an older state): the series wins and is the one cancelled
        assert_eq!(next_record_step(&[r("1", "ep"), r("2", "show")], "show", "ep"), RecordStep::Cancel("2".into()));
    }
    #[test]
    fn a_film_records_and_cancels() {
        assert_eq!(next_record_step(&[], "film", "film"), RecordStep::Add("film".into()));
        assert_eq!(next_record_step(&[r("3", "film")], "film", "film"), RecordStep::Cancel("3".into()));
    }
}

/// A passing line on the guide for `seconds`.
fn say(note: &str, seconds: i64) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    // the head of a long server answer is plenty
    let note: String = note.chars().take(90).collect();
    with(|s| { s.note = note; s.note_until = now + seconds; });
}

/// Amber: how many re-tunes a failing live stream gets, and over how long, before the player is
/// left to show its error (or leave). A stream that dies at once every time must not loop.
const RETUNE_MAX: usize = 3;
const RETUNE_WINDOW_MS: u64 = 120_000;
const RETUNE_GAP_MS: u64 = 3_000;

/// Pure policy for [`retune`]: may another re-tune start at `now_ms`, given the starts so far
/// (oldest first)? Drops the ones older than the window.
pub(crate) fn retune_allowed(starts: &mut Vec<u64>, now_ms: u64) -> bool {
    starts.retain(|t| now_ms.saturating_sub(*t) < RETUNE_WINDOW_MS);
    if starts.len() >= RETUNE_MAX { return false; }
    if starts.last().is_some_and(|t| now_ms.saturating_sub(*t) < RETUNE_GAP_MS) { return false; }
    starts.push(now_ms);
    true
}

/// Amber: a live stream failed or ended under the player (PMS drops a grab it stops hearing
/// about; the transcoder can also die). Tune the same channel again and let the frame loop play
/// the new session (`take_ready`), instead of leaving the viewer on an error or back at the guide.
/// Returns true while a re-tune is in flight or was just started, so the caller keeps the player
/// where it is; false when the stream is not live, the channel is unknown or the budget is spent.
pub(crate) fn retune(now_ms: u64) -> bool {
    static STARTS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let Some((rk, _)) = plx_media::route::timeline_identity() else { return false };
    if !rk.starts_with("/livetv/sessions/") { return false; }
    if with(|s| s.tuning.is_some() || s.ready.is_some()) { return true; }
    let Some(channel) = with(|s| s.playing.as_ref().map(|(c, _)| c.clone())) else { return false };
    let allowed = retune_allowed(&mut STARTS.lock().unwrap_or_else(|e| e.into_inner()), now_ms);
    if !allowed {
        plx_base::eventlog::log("livetv: re-tune budget spent - leaving the failed stream to the player");
        return false;
    }
    plx_base::eventlog::log(&format!("livetv: stream lost - tuning channel {channel} again"));
    tune(channel);
    with(|s| s.lost = s.tuning.is_some());
    true
}

#[cfg(test)]
mod retune_tests {
    use super::retune_allowed;
    #[test]
    fn three_in_the_window_then_no_more() {
        let mut v = Vec::new();
        assert!(retune_allowed(&mut v, 10_000));
        assert!(!retune_allowed(&mut v, 11_000), "too soon after the last");
        assert!(retune_allowed(&mut v, 14_000));
        assert!(retune_allowed(&mut v, 18_000));
        assert!(!retune_allowed(&mut v, 22_000), "fourth inside the window");
    }
    #[test]
    fn the_window_forgets() {
        let mut v = Vec::new();
        for t in [0, 4_000, 8_000] { assert!(retune_allowed(&mut v, t)); }
        assert!(retune_allowed(&mut v, 125_000));
    }
}

fn short(id: &str) -> &str {
    &id[..id.len().min(13)]
}

/// Amber: while a tune is in flight (and until its session is handed to the player), the channel's
/// name and what it is airing, for the tuning screen (`Bridge::draw_chrome`).
pub(crate) fn tuning_label() -> Option<(String, String)> {
    with(|s| {
        let id = s.tuning.clone()?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let channel = s.channels.iter().find(|c| c.id == id).map(|c| c.title.clone()).unwrap_or_default();
        let programme = s.grid.iter().find(|p| p.channel == id && p.begins <= now && now < p.ends)
            .map(|p| if p.subtitle.is_empty() { p.title.clone() } else { format!("{} \u{b7} {}", p.title, p.subtitle) })
            .unwrap_or_default();
        Some((channel, programme))
    })
}

/// Amber: BACK while the tuning screen is up (`draw_tuning_screen`) gives the tune up.
#[cfg(test)]
mod cancel_tests {
    use super::*;

    fn tuning(channel: &str) -> u32 {
        with(|s| {
            s.tuning = Some(channel.to_string());
            s.ready = None;
            s.tune_failed = false;
            s.lost = false;
            s.playing = None;
            s.tune_id
        })
    }

    #[test]
    fn a_cancelled_tune_takes_the_tuning_screen_down_and_never_plays() {
        let _g = plx_base::testlock::serial();
        let id = tuning("102");
        assert!(tuning_label().is_some());
        assert!(cancel_tune(), "BACK is the tuning screen's");
        assert!(tuning_label().is_none(), "the tuning screen is gone");
        assert!(!land_tune(id, "102".into(), Some(Default::default())), "the server's late answer is not wanted");
        assert!(take_ready().is_none(), "so nothing starts playing");
        assert!(with(|s| s.playing.is_none() && !s.tune_failed), "and it is not told as a failure");
    }

    #[test]
    fn a_late_answer_does_not_end_the_tune_that_followed_the_cancelled_one() {
        let _g = plx_base::testlock::serial();
        let old = tuning("102");
        assert!(cancel_tune());
        let new = tuning("7");
        assert!(!land_tune(old, "102".into(), Some(Default::default())));
        assert_eq!(with(|s| s.tuning.clone()), Some("7".to_string()), "still tuning the second channel");
        assert!(land_tune(new, "7".into(), Some(Default::default())));
        assert!(take_ready().is_some());
        with(|s| s.playing = None);
    }

    #[test]
    fn with_no_tune_in_flight_back_is_the_pages() {
        let _g = plx_base::testlock::serial();
        with(|s| { s.tuning = None; s.ready = None; });
        assert!(!cancel_tune());
    }

    #[test]
    fn giving_up_on_a_lost_stream_also_leaves_the_player() {
        let _g = plx_base::testlock::serial();
        tuning("102");
        with(|s| s.lost = true);
        assert!(!cancel_tune(), "the player under it has a dead stream: BACK goes on to it");
        assert!(tuning_label().is_none());
    }
}
