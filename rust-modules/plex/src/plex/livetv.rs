//! Amber: Live TV from the server's DVR - its channels, the guide grid and tuning a channel.
//!
//! Shapes measured on a PMS 1.43.5 with one DVR (an HDHomeRun-style tuner and an XMLTV guide):
//! - `GET /livetv/dvrs` -> `MediaContainer.Dvr[]` with `key` and `epgIdentifier`;
//! - `GET /<epg>/lineups/dvr/channels` -> `MediaContainer.Channel[]` with `id`, `vcn`, `title`,
//!   `callSign`, `thumb`;
//! - `GET /<epg>/grid?type=1,4&sort=beginsAt&endsAt>=T0&beginsAt<=T1` -> `MediaContainer.Metadata[]`,
//!   one per airing, its `Media[0]` naming `channelIdentifier`, `beginsAt`, `endsAt`;
//! - `POST /livetv/dvrs/<key>/channels/<channel>/tune` -> a subscription whose grab operation's
//!   (`<channel>` is the guide's `channelIdentifier`, as Plex Web sends it; the POST must carry an
//!   `X-Plex-Session-Identifier` or PMS answers 400. Other forms are tried after it, `livetv_tune_any`)
//!   metadata `key` is the live session, `/livetv/sessions/<uuid>`, playable like a library item.

use super::Client;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveDvr {
    pub key: String,
    pub epg: String,
    /// `Device[].ChannelMapping[]`: (the guide's channel id, the tuner's own channel, its key).
    pub mappings: Vec<(String, String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveChannel {
    pub id: String,
    pub number: String,
    pub grid_key: String,
    pub title: String,
    pub thumb: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LiveProgramme {
    pub channel: String,
    /// Unix seconds.
    pub begins: i64,
    pub ends: i64,
    /// The show (an episode's series) or the film.
    pub title: String,
    /// An episode's own title; empty for a film.
    pub subtitle: String,
    pub season: i32,
    pub episode: i32,
    pub year: i32,
    pub summary: String,
    pub rating: String,
    pub thumb: String,
    /// Landscape art: the airing's fan art, its show's, else an episode's still.
    pub art: String,
    /// Amber: what a recording rule is made for - the film's own guid, or an episode's SHOW guid
    /// (`tv.plex.xmltv://show/<title>`). Empty from a guide cached before this existed.
    #[serde(default)]
    pub record_guid: String,
    /// Amber: the airing's own guid - what "record this episode" is made for (a film's is its
    /// `record_guid`).
    #[serde(default)]
    pub episode_guid: String,
}

fn s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn n(v: &Value, k: &str) -> i64 {
    match v.get(k) {
        Some(Value::Number(x)) => x.as_i64().unwrap_or(0),
        Some(Value::String(x)) => x.parse().unwrap_or(0),
        _ => 0,
    }
}

fn arr<'a>(v: &'a Value, path: &str) -> &'a [Value] {
    v.pointer(path).and_then(|x| x.as_array()).map_or(&[], |a| a.as_slice())
}

/// The path a playable item is addressed by: a library item's ratingKey becomes
/// `/library/metadata/<rk>`; a key that is already a path (a live session) is used as it is.
pub fn item_path(rating_key: &str) -> String {
    if rating_key.starts_with('/') { rating_key.to_owned() } else { format!("/library/metadata/{rating_key}") }
}

pub fn parse_dvrs(body: &[u8]) -> Vec<LiveDvr> {
    let Ok(v) = serde_json::from_slice::<Value>(body) else { return Vec::new() };
    arr(&v, "/MediaContainer/Dvr").iter()
        .map(|d| LiveDvr {
            key: s(d, "key"),
            epg: s(d, "epgIdentifier"),
            mappings: d.get("Device").and_then(|x| x.as_array()).map_or(&[][..], |a| a.as_slice()).iter()
                .flat_map(|dev| dev.get("ChannelMapping").and_then(|x| x.as_array()).map_or(&[][..], |a| a.as_slice()))
                .map(|m| (s(m, "lineupIdentifier"), s(m, "deviceIdentifier"), s(m, "channelKey")))
                .collect(),
        })
        .filter(|d| !d.key.is_empty() && !d.epg.is_empty())
        .collect()
}

pub fn parse_channels(body: &[u8]) -> Vec<LiveChannel> {
    let Ok(v) = serde_json::from_slice::<Value>(body) else { return Vec::new() };
    let mut out: Vec<LiveChannel> = arr(&v, "/MediaContainer/Channel").iter().map(|c| LiveChannel {
        id: s(c, "id"),
        number: s(c, "vcn"),
        grid_key: s(c, "gridKey"),
        title: { let t = s(c, "title"); if t.is_empty() { s(c, "callSign") } else { t } },
        thumb: s(c, "thumb"),
    }).filter(|c| !c.id.is_empty()).collect();
    // channel-number order, numerically where the numbers are numbers
    out.sort_by(|a, b| {
        let (x, y) = (a.number.parse::<f64>(), b.number.parse::<f64>());
        match (x, y) {
            (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
            _ => a.number.cmp(&b.number),
        }
    });
    out
}

pub fn parse_grid(body: &[u8]) -> Vec<LiveProgramme> {
    let Ok(v) = serde_json::from_slice::<Value>(body) else { return Vec::new() };
    let mut out = Vec::new();
    for m in arr(&v, "/MediaContainer/Metadata") {
        let kind = s(m, "type");
        let episode = kind == "episode";
        for media in m.get("Media").and_then(|x| x.as_array()).map_or(&[][..], |a| a.as_slice()) {
            let channel = s(media, "channelIdentifier");
            let (begins, ends) = (n(media, "beginsAt"), n(media, "endsAt"));
            if channel.is_empty() || ends <= begins { continue; }
            let title = if episode { s(m, "grandparentTitle") } else { s(m, "title") };
            let thumb = [s(m, "grandparentThumb"), s(m, "thumb"), s(m, "parentThumb")]
                .into_iter().find(|t| !t.is_empty()).unwrap_or_default();
            let still = if episode { s(m, "thumb") } else { String::new() };
            let art = [s(m, "art"), s(m, "grandparentArt"), still]
                .into_iter().find(|t| !t.is_empty()).unwrap_or_default();
            out.push(LiveProgramme {
                channel,
                begins,
                ends,
                title: if title.is_empty() { s(m, "title") } else { title },
                subtitle: if episode { s(m, "title") } else { String::new() },
                season: if episode { n(m, "parentIndex") as i32 } else { 0 },
                episode: if episode { n(m, "index") as i32 } else { 0 },
                year: n(m, "year") as i32,
                summary: s(m, "summary"),
                rating: s(m, "contentRating"),
                thumb,
                art,
                record_guid: if episode { s(m, "grandparentGuid") } else { s(m, "guid") },
                episode_guid: s(m, "guid"),
            });
        }
    }
    out.sort_by(|a, b| a.channel.cmp(&b.channel).then(a.begins.cmp(&b.begins)));
    out.dedup_by(|a, b| a.channel == b.channel && a.begins == b.begins);
    out
}

/// The live session a tune answered with: the first `key` under `/livetv/sessions/` anywhere in it.
pub fn parse_tune(body: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    fn find(v: &Value) -> Option<String> {
        match v {
            Value::Object(o) => {
                if let Some(Value::String(k)) = o.get("key") {
                    if k.starts_with("/livetv/sessions/") {
                        // the session itself, not one of its stream files
                        let mut parts = k.trim_start_matches('/').split('/');
                        let (a, b, c) = (parts.next()?, parts.next()?, parts.next()?);
                        return Some(format!("/{a}/{b}/{c}"));
                    }
                }
                o.values().find_map(find)
            }
            Value::Array(a) => a.iter().find_map(find),
            _ => None,
        }
    }
    find(&v)
}

/// A fresh playback session id for one tune, uuid-shaped (the kernel's, where there is one).
fn session_id() -> String {
    if let Ok(u) = std::fs::read_to_string("/proc/sys/kernel/random/uuid") {
        let t = u.trim();
        if !t.is_empty() { return t.to_string(); }
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let h = format!("{:016x}{:016x}", t, n.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ t.rotate_left(17));
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

static SESSIONS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

fn remember_session(path: &str, id: &str) {
    let mut s = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    s.retain(|(p, _)| p != path);
    s.push((path.to_owned(), id.to_owned()));
    let n = s.len();
    if n > 8 { s.drain(..n - 8); }
}

/// The playback session a tuned live session was opened under, so the stream that plays it joins
/// that session instead of starting another (PMS drops a stream whose session never tuned).
pub fn playback_session_for(path: &str) -> Option<String> {
    let s = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    s.iter().rev().find(|(p, _)| p == path).map(|(_, id)| id.clone())
}

/// Amber: a channel's address on the server, `/livetv/dvrs/<dvr>/channels/<channel>` (what a tune posts to), as a
/// controller names one to play (`docs/remote-play.md`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelKey {
    pub dvr: String,
    /// The channel's segment as it arrived, and percent-decoded: whoever relays it may have decoded it already.
    pub sent: String,
    pub decoded: String,
}

pub fn parse_channel_key(key: &str) -> Option<ChannelKey> {
    let (dvr, sent) = key.strip_prefix("/livetv/dvrs/")?.split_once("/channels/")?;
    let plain = |s: &str| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control);
    if !plain(dvr) || dvr.contains('/') || !plain(sent) { return None; }
    Some(ChannelKey { dvr: dvr.to_owned(), sent: sent.to_owned(), decoded: dec(sent) })
}

/// `%41` in a path segment; anything that is not a well-formed escape stays as it is.
fn dec(x: &str) -> String {
    let b = x.as_bytes();
    let hex = |i: usize| b.get(i).and_then(|c| char::from(*c).to_digit(16)).map(|d| d as u8);
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(hi), Some(lo)) => { out.push(hi * 16 + lo); i += 3; }
            (c, ..) => { out.push(c); i += 1; }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| x.to_owned())
}

fn enc(x: &str) -> String {
    let mut out = String::new();
    for b in x.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl Client {
    pub fn livetv_dvrs(&self) -> Option<Vec<LiveDvr>> {
        let body = self.body_2xx_bulk("/livetv/dvrs", &[crate::http::ACCEPT_JSON])?;
        Some(parse_dvrs(&body))
    }

    pub fn livetv_channels(&self, epg: &str) -> Option<Vec<LiveChannel>> {
        let body = self.body_2xx_bulk(&format!("/{epg}/lineups/dvr/channels"), &[crate::http::ACCEPT_JSON])?;
        Some(parse_channels(&body))
    }

    /// Every airing that overlaps `[from, to)` (unix seconds).
    pub fn livetv_grid(&self, epg: &str, from: i64, to: i64) -> Option<Vec<LiveProgramme>> {
        let path = format!("/{epg}/grid?type=1%2C4&sort=beginsAt&endsAt%3E={from}&beginsAt%3C={to}");
        let body = self.body_2xx_bulk(&path, &[crate::http::ACCEPT_JSON])?;
        Some(parse_grid(&body))
    }

    /// Tune `channel` on `dvr`: the live session to play, `/livetv/sessions/<uuid>`. `Err` says
    /// why not - the status and the head of the server's answer (never the request: the token is
    /// on it) - for the event log.
    /// Tune the first of `candidates` (the forms one channel goes by: the tuner's channel, its
    /// number, the guide's id...) the server accepts. Every refusal is in the `Err`, in order.
    pub fn livetv_tune_any(&self, dvr: &str, candidates: &[String]) -> Result<String, String> {
        let mut why = Vec::new();
        let id = session_id();
        for c in candidates.iter().filter(|c| !c.is_empty()) {
            match self.livetv_tune_as(dvr, c, &id) {
                Ok(session) => {
                    remember_session(&session, &id);
                    if !why.is_empty() {
                        plx_base::eventlog::log(&format!("livetv: tune took channel form {c} after: {}", why.join(" | ")));
                    }
                    return Ok(session);
                }
                Err(e) => why.push(e),
            }
        }
        Err(why.join(" | "))
    }

    pub fn livetv_tune(&self, dvr: &str, channel: &str) -> Result<String, String> {
        self.livetv_tune_as(dvr, channel, &session_id())
    }

    /// Tune under the playback session `id`: the grab belongs to that session, and the stream
    /// that plays it must name the same one ([`playback_session_for`]).
    pub fn livetv_tune_as(&self, dvr: &str, channel: &str, id: &str) -> Result<String, String> {
        let path = format!("/livetv/dvrs/{}/channels/{}/tune", enc(dvr), enc(channel));
        // PMS answers a tune without a playback session id with a bare 400 (Plex Web sends
        // `X-Plex-Session-Identifier` on this POST, and the same id as the stream's session).
        let session = format!("X-Plex-Session-Identifier: {id}");
        let reply = self.send(&path, crate::http::Method::Post, &[crate::http::ACCEPT_JSON, &session])
            .ok_or_else(|| format!("no answer (channel {channel})"))?;
        let head = || String::from_utf8_lossy(&reply.body[..reply.body.len().min(160)]).replace('\n', " ");
        if !reply.ok() {
            return Err(format!("HTTP {} (channel {channel}): {}", reply.status, head()));
        }
        parse_tune(&reply.body).ok_or_else(|| format!("no session in the answer (channel {channel}): {}", head()))
    }
}

// ---- Amber: recording (the DVR) --------------------------------------------------------------------
// Shapes measured on the same PMS 1.43.5:
// - `GET /media/subscriptions/template?guid=<show or film guid>` -> `SubscriptionTemplate[0].
//   MediaSubscription[]`: `type` (2 = show, 1 = movie), `targetLibrarySectionID`, `parameters` (an
//   already-encoded query string to send back as it is), and `Setting[]` with each one's `id` and
//   default `value`. An EPISODE's guid answers with two of them, "This Episode" (type 4, the selected
//   one) and "All Episodes" (type 2); a show's with the second alone, a film's with its own (type 1);
// - `POST /media/subscriptions?...` creates a rule; `DELETE /media/subscriptions/<id>` cancels it;
// - `PUT /media/subscriptions/<id>?prefs[..]=..` changes a rule's settings (its library is not one);
// - `GET /media/subscriptions` lists the rules, `/media/subscriptions/scheduled` what will record.

/// What the server says a rule for one show or film is made of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordTemplate {
    pub kind: i64,
    pub section: i64,
    /// Encoded `a=b&c=d`, the server's own, sent back untouched.
    pub parameters: String,
    /// `(setting id, default value)`.
    pub prefs: Vec<(String, String)>,
    /// The same settings as the server describes them, for a page that offers them.
    pub settings: Vec<RecordSetting>,
    /// The one the server would pick itself.
    pub selected: bool,
}

/// One setting of a recording rule, as the server describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordSetting {
    pub id: String,
    pub label: String,
    /// Its value (a template's is the default); empty is a value too (`lineupChannel`: any channel).
    pub value: String,
    /// `(value, label)` in the server's order, decoded; empty for a free number or a switch.
    pub choices: Vec<(String, String)>,
}

/// A rule's or a template's `Setting[]`, without the ones the server hides.
fn parse_settings(m: &Value) -> Vec<RecordSetting> {
    let shown = |st: &&Value| !st.get("hidden").is_some_and(|h| h.as_bool() == Some(true) || h.as_i64() == Some(1));
    m.get("Setting").and_then(|x| x.as_array()).map_or_else(Vec::new, |a| a.iter().filter(shown).filter_map(|st| {
        let id = s(st, "id");
        if id.is_empty() { return None; }
        let choices = s(st, "enumValues").split('|').filter_map(|c| {
            let (value, label) = c.split_once(':')?;
            (!label.is_empty()).then(|| (dec(value), dec(label)))
        }).collect();
        Some(RecordSetting { id, label: s(st, "label"), value: s(st, "value"), choices })
    }).collect())
}

/// Every rule the server offers for what was asked about.
pub fn parse_templates(body: &[u8]) -> Vec<RecordTemplate> {
    let Ok(v) = serde_json::from_slice::<Value>(body) else { return Vec::new() };
    arr(&v, "/MediaContainer/SubscriptionTemplate/0/MediaSubscription").iter().filter_map(|m| {
        let parameters = s(m, "parameters");
        if parameters.is_empty() { return None; }
        let prefs = m.get("Setting").and_then(|x| x.as_array()).map_or_else(Vec::new, |a| {
            a.iter().filter_map(|st| {
                let (id, value) = (s(st, "id"), s(st, "value"));
                // an empty value is the server's default; sending it adds nothing
                (!id.is_empty() && !value.is_empty()).then_some((id, value))
            }).collect()
        });
        Some(RecordTemplate { kind: n(m, "type"), section: n(m, "targetLibrarySectionID"), parameters, prefs,
            settings: parse_settings(m), selected: m.get("selected").and_then(|x| x.as_bool()) == Some(true) })
    }).collect()
}

/// The one the server marks selected, else the first.
pub fn parse_template(body: &[u8]) -> Option<RecordTemplate> {
    let mut all = parse_templates(body);
    let at = all.iter().position(|t| t.selected).unwrap_or(0);
    (at < all.len()).then(|| all.swap_remove(at))
}

impl RecordTemplate {
    /// Set `id` to `value` in what [`create_path`] sends. An empty value is the server's own default and is left out.
    pub fn set(&mut self, id: &str, value: &str) {
        self.prefs.retain(|(k, _)| k != id);
        if !value.is_empty() { self.prefs.push((id.to_owned(), value.to_owned())); }
    }
}

/// The PUT that changes a rule's settings. An empty value is sent: it is how a limit is taken off again.
pub fn edit_path(id: &str, prefs: &[(String, String)]) -> String {
    let list: Vec<String> = prefs.iter().map(|(k, v)| format!("prefs%5B{}%5D={}", enc(k), enc(v))).collect();
    format!("/media/subscriptions/{id}?{}", list.join("&"))
}

fn is_rule_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The POST that creates a rule from its template.
pub fn create_path(t: &RecordTemplate) -> String {
    let mut path = format!(
        "/media/subscriptions?targetLibrarySectionID={}&targetSectionLocationID=-1&type={}&includeGrabs=1&{}",
        t.section, t.kind, t.parameters);
    for (id, value) in &t.prefs {
        path.push_str(&format!("&prefs%5B{}%5D={}", enc(id), enc(value)));
    }
    path
}

/// A recording rule the server holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveRule {
    /// The id `DELETE /media/subscriptions/<id>` takes.
    pub id: String,
    pub title: String,
    /// The show's or film's guid, when the server says it.
    pub guid: String,
    /// 2 a series, 4 a single episode, 1 a film.
    pub kind: i64,
    /// A single episode's own title (empty for a series).
    pub detail: String,
    /// What the rule is set to; empty when the server did not say.
    pub settings: Vec<RecordSetting>,
    /// Its poster, a server path or an address (may be empty).
    pub thumb: String,
    /// A single episode's show, by guid (empty when the server did not say, and for a series or film).
    pub show: String,
}

pub fn parse_rules(body: &[u8]) -> Vec<LiveRule> {
    let Ok(v) = serde_json::from_slice::<Value>(body) else { return Vec::new() };
    arr(&v, "/MediaContainer/MediaSubscription").iter().filter_map(|m| {
        // `key` is the id, or the path ending in it
        let key = s(m, "key");
        let id = key.rsplit('/').next().unwrap_or("").to_string();
        if id.is_empty() { return None; }
        let target = m.get("Directory").or_else(|| m.get("Video")).unwrap_or(m);
        // a single episode lists under `Video`: its show's title is the name, its own title the detail
        let show = s(target, "grandparentTitle");
        let (title, detail) = if show.is_empty() {
            ([s(target, "title"), s(m, "title")].into_iter().find(|t| !t.is_empty()).unwrap_or_default(), String::new())
        } else {
            (show, s(target, "title"))
        };
        let thumb = [s(target, "thumb"), s(target, "grandparentThumb")].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
        Some(LiveRule { id, title, guid: s(target, "guid"), kind: n(m, "type"), detail, settings: parse_settings(m), thumb, show: s(target, "grandparentGuid") })
    }).collect()
}

/// The id of the rule a create answered with.
pub fn parse_created(body: &[u8]) -> Option<String> {
    parse_rules(body).into_iter().next().map(|r| r.id)
}

/// A recording the server has lined up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveScheduled {
    pub title: String,
    /// "S4 E5 Lupercalia" for an episode, the year for a film.
    pub detail: String,
    pub begins: i64,
    pub ends: i64,
    /// The rule that lined it up.
    pub rule: String,
    /// The airing's own guid, its guide channel and that channel's name, and a poster; each may be empty.
    pub guid: String,
    pub channel: String,
    pub channel_title: String,
    pub thumb: String,
}

/// `GET /media/subscriptions/scheduled`. Read leniently: the entries' shape was only measured empty
/// (a server holding rules was not at hand), so each entry is read as the guide's own metadata
/// shape, directly or under `Metadata`/`Video`.
pub fn parse_scheduled(body: &[u8]) -> Vec<LiveScheduled> {
    let Ok(v) = serde_json::from_slice::<Value>(body) else { return Vec::new() };
    let mut entries = arr(&v, "/MediaContainer/MediaGrabOperation");
    if entries.is_empty() { entries = arr(&v, "/MediaContainer/Metadata"); }
    let mut out: Vec<LiveScheduled> = entries.iter().filter_map(|e| {
        let item = e.get("Metadata").or_else(|| e.get("Video")).unwrap_or(e);
        let media = item.pointer("/Media/0");
        let at = |k: &str| media.map_or(0, |m| n(m, k)).max(n(item, k)).max(n(e, k));
        let show = s(item, "grandparentTitle");
        let (title, detail) = if show.is_empty() {
            (s(item, "title"), if n(item, "year") > 0 { n(item, "year").to_string() } else { String::new() })
        } else {
            let (season, ep) = (n(item, "parentIndex"), n(item, "index"));
            let sub = s(item, "title");
            (show, if season > 0 || ep > 0 { format!("S{season} E{ep} {sub}").trim().to_string() } else { sub })
        };
        if title.is_empty() { return None; }
        let of_media = |k: &str| media.map_or(String::new(), |m| s(m, k));
        let thumb = [s(item, "grandparentThumb"), s(item, "thumb")].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
        Some(LiveScheduled { title, detail, begins: at("beginsAt"), ends: at("endsAt"), rule: s(e, "mediaSubscriptionID"),
            guid: s(item, "guid"), channel: of_media("channelIdentifier"), channel_title: of_media("channelTitle"), thumb })
    }).collect();
    out.sort_by_key(|r| r.begins);
    out
}

impl Client {
    pub fn livetv_scheduled(&self) -> Option<Vec<LiveScheduled>> {
        let body = self.body_2xx_bulk("/media/subscriptions/scheduled", &[crate::http::ACCEPT_JSON])?;
        Some(parse_scheduled(&body))
    }

    pub fn livetv_rules(&self) -> Option<Vec<LiveRule>> {
        let body = self.body_2xx_bulk("/media/subscriptions", &[crate::http::ACCEPT_JSON])?;
        Some(parse_rules(&body))
    }

    /// Record `guid` (a show's, or a film's): read the server's template for it, create a rule from
    /// it. `Ok` is the new rule's id. `Err` says why not, for the event log and the guide's note.
    /// THIS WRITES to the server.
    pub fn livetv_record(&self, guid: &str) -> Result<String, String> {
        let body = self.livetv_template_body(guid).ok_or("no template from the server")?;
        let tpl = parse_template(&body).ok_or("the server's template was empty")?;
        self.livetv_create(&tpl)
    }

    fn livetv_template_body(&self, guid: &str) -> Option<Vec<u8>> {
        self.body_2xx_bulk(&format!("/media/subscriptions/template?guid={}", enc(guid)), &[crate::http::ACCEPT_JSON])
    }

    /// Every rule the server offers for `guid`: this episode and its series, or a film. `None`: no answer.
    pub fn livetv_templates(&self, guid: &str) -> Option<Vec<RecordTemplate>> {
        Some(parse_templates(&self.livetv_template_body(guid)?))
    }

    /// One rule, with its settings.
    pub fn livetv_rule(&self, id: &str) -> Option<LiveRule> {
        if !is_rule_id(id) { return None; }
        let body = self.body_2xx_bulk(&format!("/media/subscriptions/{id}"), &[crate::http::ACCEPT_JSON])?;
        parse_rules(&body).into_iter().next()
    }

    /// The airings of one show that begin between `from` and `to`, soonest first. Measured: the guide's
    /// `show.guid` filter answers in 56 ms where the unfiltered days took 5 s and 4.6 MB.
    pub fn livetv_show_airings(&self, epg: &str, show: &str, from: i64, to: i64) -> Option<Vec<LiveProgramme>> {
        let path = format!("/{epg}/grid?type=4&beginsAt%3E={from}&beginsAt%3C={to}&show.guid={}", enc(show));
        let mut airings = parse_grid(&self.body_2xx_bulk(&path, &[crate::http::ACCEPT_JSON])?);
        // a server that does not know the filter answers with everything
        airings.retain(|p| p.record_guid == show && p.begins >= from);
        airings.sort_by_key(|p| p.begins);
        Some(airings)
    }

    /// Change a rule's settings. THIS WRITES to the server.
    pub fn livetv_edit(&self, id: &str, prefs: &[(String, String)]) -> Result<(), String> {
        if !is_rule_id(id) { return Err("not a rule id".into()); }
        let reply = self.send(&edit_path(id, prefs), crate::http::Method::Put, &[crate::http::ACCEPT_JSON])
            .ok_or("no answer to the change")?;
        if reply.ok() { Ok(()) } else { Err(format!("HTTP {}", reply.status)) }
    }

    /// Create a rule from its template. `Ok` is the new rule's id. THIS WRITES to the server.
    pub fn livetv_create(&self, tpl: &RecordTemplate) -> Result<String, String> {
        let reply = self.send(&create_path(tpl), crate::http::Method::Post, &[crate::http::ACCEPT_JSON])
            .ok_or("no answer to the record request")?;
        if !reply.ok() {
            let head = String::from_utf8_lossy(&reply.body[..reply.body.len().min(160)]).replace('\n', " ");
            return Err(format!("HTTP {}: {head}", reply.status));
        }
        Ok(parse_created(&reply.body).unwrap_or_default())
    }

    /// Cancel a rule. THIS WRITES to the server.
    pub fn livetv_cancel(&self, id: &str) -> Result<(), String> {
        if !is_rule_id(id) { return Err("not a rule id".into()); }
        let reply = self.send(&format!("/media/subscriptions/{id}"), crate::http::Method::Delete, &[crate::http::ACCEPT_JSON])
            .ok_or("no answer to the cancel request")?;
        if reply.ok() { Ok(()) } else { Err(format!("HTTP {}", reply.status)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_grid_airing_reads_as_a_programme_on_its_channel() {
        let body = br#"{"MediaContainer":{"Metadata":[{"type":"episode","title":"The Internet","grandparentTitle":"Outnumbered",
            "index":2,"parentIndex":3,"summary":"s","contentRating":"au","grandparentThumb":"/t",
            "Media":[{"channelIdentifier":"C2.146","beginsAt":100,"endsAt":200}]}]}}"#;
        let g = parse_grid(body);
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].title.as_str(), g[0].subtitle.as_str(), g[0].season, g[0].episode), ("Outnumbered", "The Internet", 3, 2));
        assert_eq!((g[0].channel.as_str(), g[0].begins, g[0].ends), ("C2.146", 100, 200));
    }
    #[test]
    fn a_channels_key_is_read_encoded_or_not() {
        let k = parse_channel_key("/livetv/dvrs/18/channels/102").unwrap();
        assert_eq!((k.dvr.as_str(), k.sent.as_str(), k.decoded.as_str()), ("18", "102", "102"));
        let k = parse_channel_key("/livetv/dvrs/18/channels/ABC%2FNews%20+1").unwrap();
        assert_eq!((k.sent.as_str(), k.decoded.as_str()), ("ABC%2FNews%20+1", "ABC/News +1"));
        assert_eq!(parse_channel_key("/livetv/dvrs/18/channels/ABC/News +1").unwrap().sent, "ABC/News +1");
        assert_eq!(parse_channel_key("/livetv/dvrs/1/channels/50%").unwrap().decoded, "50%");
        for bad in ["/livetv/dvrs/18/channels/", "/livetv/dvrs//channels/102", "/livetv/dvrs/1/2/channels/102",
            "/livetv/sessions/abc", "/library/metadata/102", "102", "/livetv/dvrs/18/channels/a\nb"] {
            assert_eq!(parse_channel_key(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_tune_answers_with_its_session() {
        let body = br#"{"MediaContainer":{"MediaSubscription":[{"MediaGrabOperation":[{"Metadata":{"key":"/livetv/sessions/abc/def/index.m3u8"}}]}]}}"#;
        assert_eq!(parse_tune(body).as_deref(), Some("/livetv/sessions/abc"));
    }
    #[test]
    fn a_session_path_is_its_own_item_path() {
        assert_eq!(item_path("123"), "/library/metadata/123");
        assert_eq!(item_path("/livetv/sessions/abc"), "/livetv/sessions/abc");
    }

    #[test]
    fn a_template_becomes_the_create_request() {
        let body = br#"{"MediaContainer":{"size":1,"SubscriptionTemplate":[{"MediaSubscription":[{"parameters":"hints%5Bguid%5D=g&params%5BlibraryType%5D=2","selected":true,"type":2,"targetLibrarySectionID":3,
            "Setting":[{"id":"onlyNewAirings","value":"1"},{"id":"lineupChannel","value":""},{"id":"minVideoQuality","value":"0"}]}]}]}}"#;
        let t = parse_template(body).unwrap();
        assert_eq!((t.kind, t.section), (2, 3));
        assert_eq!(t.prefs, [("onlyNewAirings".to_string(), "1".to_string()), ("minVideoQuality".to_string(), "0".to_string())],
            "an empty value is left out");
        assert_eq!(create_path(&t),
            "/media/subscriptions?targetLibrarySectionID=3&targetSectionLocationID=-1&type=2&includeGrabs=1&hints%5Bguid%5D=g&params%5BlibraryType%5D=2&prefs%5BonlyNewAirings%5D=1&prefs%5BminVideoQuality%5D=0");
    }
    /// As PMS answered for an episode of a guide's show on 2026-12-29, shortened.
    const EPISODE_TEMPLATE: &[u8] = br#"{"MediaContainer":{"size":1,"SubscriptionTemplate":[{"MediaSubscription":[
        {"parameters":"hints%5Bguid%5D=ep","selected":true,"type":4,"targetLibrarySectionID":3,"title":"This Episode","Setting":[
            {"id":"startOffsetMinutes","label":"Minutes before start","type":"int","value":"0","hidden":false},
            {"id":"lineupChannel","label":"Limit to channel","type":"text","value":"","hidden":false,"enumValues":":Any|C2.146.ersatztv.org:2 Brit Com"},
            {"id":"startTimeslot","label":"Limit to airing time","type":"int","value":"-1","hidden":false,"enumValues":"-1:Any|1798621337:08%3A02 PM"},
            {"id":"oneShot","label":"","type":"bool","value":"true","hidden":true}]},
        {"parameters":"hints%5Bguid%5D=show","type":2,"targetLibrarySectionID":3,"title":"All Episodes","Setting":[
            {"id":"onlyNewAirings","label":"Airings","type":"int","value":"0","hidden":false,"enumValues":"0:New and Repeat Airings|1:New Airings Only"}]}]}]}}"#;
    #[test]
    fn an_episode_is_offered_on_its_own_and_as_its_series() {
        let t = parse_templates(EPISODE_TEMPLATE);
        assert_eq!(t.iter().map(|t| (t.kind, t.selected)).collect::<Vec<_>>(), [(4, true), (2, false)]);
        assert_eq!(t[0].settings.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["startOffsetMinutes", "lineupChannel", "startTimeslot"],
            "a hidden setting is not offered");
        assert!(t[0].prefs.iter().any(|(k, _)| k == "oneShot"), "but it is sent back");
        assert_eq!(t[0].settings[1].choices, [(String::new(), "Any".to_string()), ("C2.146.ersatztv.org".into(), "2 Brit Com".into())]);
        assert_eq!(t[0].settings[2].choices[1], ("1798621337".to_string(), "08:02 PM".to_string()), "a label is decoded");
        assert_eq!(parse_template(EPISODE_TEMPLATE).unwrap().kind, 4, "REC takes the one the server selects");
    }
    #[test]
    fn a_chosen_setting_replaces_the_default_in_the_create_request() {
        let mut t = parse_templates(EPISODE_TEMPLATE).remove(0);
        t.set("startOffsetMinutes", "5");
        t.set("lineupChannel", "C2.146.ersatztv.org");
        t.section = 4;
        let p = create_path(&t);
        assert!(p.starts_with("/media/subscriptions?targetLibrarySectionID=4&") && p.contains("&type=4&"), "{p}");
        assert!(p.contains("&prefs%5BstartOffsetMinutes%5D=5") && !p.contains("startOffsetMinutes%5D=0"), "{p}");
        assert!(p.contains("&prefs%5BlineupChannel%5D=C2.146.ersatztv.org"), "{p}");
        t.set("lineupChannel", "");
        assert!(!create_path(&t).contains("lineupChannel"));
    }
    #[test]
    fn a_change_sends_only_what_changed_and_can_take_a_limit_off() {
        let prefs = [("onlyNewAirings".to_string(), "1".to_string()), ("lineupChannel".to_string(), String::new())];
        assert_eq!(edit_path("431", &prefs), "/media/subscriptions/431?prefs%5BonlyNewAirings%5D=1&prefs%5BlineupChannel%5D=");
        assert!(!is_rule_id("4/../5") && !is_rule_id("") && is_rule_id("431"));
    }
    #[test]
    fn an_empty_template_is_none() {
        assert!(parse_template(br#"{"MediaContainer":{"size":0}}"#).is_none());
    }
    #[test]
    fn rules_read_with_their_ids() {
        let body = br#"{"MediaContainer":{"size":1,"MediaSubscription":[{"key":"/media/subscriptions/7","Directory":{"title":"Plebs","guid":"tv.plex.xmltv://show/Plebs"}}]}}"#;
        let r = parse_rules(body);
        assert_eq!(r, [LiveRule { id: "7".into(), title: "Plebs".into(), guid: "tv.plex.xmltv://show/Plebs".into(), ..Default::default() }]);
        assert!(parse_rules(br#"{"MediaContainer":{"size":0}}"#).is_empty());
    }
    #[test]
    fn scheduled_recordings_read_in_time_order() {
        let body = br#"{"MediaContainer":{"size":2,"MediaGrabOperation":[
            {"Metadata":{"grandparentTitle":"Plebs","title":"Lupercalia","parentIndex":4,"index":5,"Media":[{"beginsAt":2000,"endsAt":2600}]}},
            {"Metadata":{"title":"Film","year":1999,"Media":[{"beginsAt":1000,"endsAt":1900}]}}]}}"#;
        let r = parse_scheduled(body);
        assert_eq!((r[0].title.as_str(), r[0].begins), ("Film", 1000));
        let body = br#"{"MediaContainer":{"MediaGrabOperation":[{"mediaSubscriptionID":431,"status":"scheduled","Metadata":{"grandparentTitle":"Plebs",
            "grandparentThumb":"/t","guid":"tv.plex.xmltv://episode/Plebs/4/5","title":"L","Media":[{"beginsAt":1,"endsAt":2,"channelIdentifier":"C2.146","channelTitle":"2 Brit Com"}]}}]}}"#;
        let g = &parse_scheduled(body)[0];
        assert_eq!((g.rule.as_str(), g.guid.as_str(), g.channel.as_str(), g.channel_title.as_str(), g.thumb.as_str()),
            ("431", "tv.plex.xmltv://episode/Plebs/4/5", "C2.146", "2 Brit Com", "/t"));
        assert_eq!((r[1].title.as_str(), r[1].detail.as_str()), ("Plebs", "S4 E5 Lupercalia"));
        assert!(parse_scheduled(br#"{"MediaContainer":{"size":0}}"#).is_empty());
    }
    #[test]
    fn an_episode_rule_reads_with_the_episodes_own_guid() {
        // measured on PMS 1.43.5: a "This Episode" rule lists its episode under `Video`
        let body = br#"{"MediaContainer":{"size":1,"MediaSubscription":[{"key":"431","type":4,"title":"This Episode","Video":{"grandparentGuid":"tv.plex.xmltv://show/Plebs","grandparentTitle":"Plebs","guid":"tv.plex.xmltv://episode/Plebs/4/5","title":"Lupercalia"}}]}}"#;
        let r = parse_rules(body);
        assert_eq!((r[0].id.as_str(), r[0].guid.as_str()), ("431", "tv.plex.xmltv://episode/Plebs/4/5"));
        assert_eq!((r[0].title.as_str(), r[0].detail.as_str(), r[0].kind), ("Plebs", "Lupercalia", 4));
    }
    #[test]
    fn a_grid_airing_carries_the_guid_a_rule_is_made_for() {
        let body = br#"{"MediaContainer":{"Metadata":[{"type":"episode","title":"E","grandparentTitle":"Plebs","guid":"tv.plex.xmltv://episode/Plebs/4/5","grandparentGuid":"tv.plex.xmltv://show/Plebs",
            "Media":[{"channelIdentifier":"C1","beginsAt":1,"endsAt":2}]},{"type":"movie","title":"M","guid":"tv.plex.xmltv://movie/M/1999",
            "Media":[{"channelIdentifier":"C1","beginsAt":3,"endsAt":4}]}]}}"#;
        let g = parse_grid(body);
        assert_eq!(g[0].record_guid, "tv.plex.xmltv://show/Plebs");
        assert_eq!(g[0].episode_guid, "tv.plex.xmltv://episode/Plebs/4/5");
        assert_eq!(g[1].record_guid, "tv.plex.xmltv://movie/M/1999");
    }
}
