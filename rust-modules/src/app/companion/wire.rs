//! Amber: **remote play's messages, read and written** — pure, no IO.
//!
//! In: the `<Command>` envelope a poll returns, read into a [`Request`]. Out: the acknowledgement and
//! the timeline XML. The XML reader and the envelope's attribute rules are upstream's
//! (plyn-tv/plyn, `app/companion/wire.rs`), which were fitted to what PMS really sends: the
//! controller's query parameters arrive as `query…` attributes with their case bent
//! (`queryPlayqueueid`), or as one `query` string, or inside the path.

/// Everything here that can refuse an envelope. The caller drops what it cannot read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WireError { Malformed, TooLarge }

const MAX_QUERY_PARAMS: usize = 64;
const MAX_COMMANDS: usize = 16;

/// A play queue on the server and the row of it that plays; empty where not named.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Queue { pub(crate) id: String, pub(crate) item: String }

/// What a controller may ask the player to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Start `rk`, on the server with this `machineIdentifier` (the one that relayed it when absent), at
    /// `offset_ms`: `None` resumes where it was left. `queue` is the controller's own play queue.
    PlayMedia { machine: Option<String>, rk: String, offset_ms: Option<i64>, queue: Queue },
    /// Tune a live channel, named by its address on the server (`parse_channel_key`).
    TuneChannel { machine: Option<String>, key: String },
    Play,
    Pause,
    Stop,
    SeekTo { ms: i64 },
    StepBack,
    StepForward,
    Previous,
    Next,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    Act(Action),
    /// Ask what is playing; `wait` holds the answer until something changes.
    Poll { wait: bool },
    Subscribe,
    Unsubscribe,
    /// Understood and deliberately not performed (volume, streams, navigation), or not known.
    Ignored,
}

/// One `<Command>`: the id its reply goes back under, the controller's own command number, and what it asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Command {
    pub(crate) proxy_id: String,
    pub(crate) command_id: i64,
    pub(crate) request: Request,
    /// The `key` a `playMedia` came with, as the server relayed it, for the event log: its own query
    /// (where a token would be) is left off. Empty for any other command.
    pub(crate) key: String,
}

type Params = Vec<(String, String)>;

fn param<'a>(params: &'a Params, key: &str) -> Option<&'a str> {
    params.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.trim()).filter(|v| !v.is_empty())
}

fn millis(params: &Params, key: &str) -> Option<i64> {
    // ns are what the player counts in, so an offset that would overflow them is not one.
    param(params, key)?.parse::<i64>().ok().filter(|ms| *ms >= 0 && ms.checked_mul(1_000_000).is_some())
}

fn rating_key(params: &Params) -> Option<String> {
    let valid = |s: &str| !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(rk) = param(params, "ratingKey") {
        return valid(rk).then(|| rk.to_owned());
    }
    // Only a library item's own path: `/playQueues/7` ends in digits too and is not one.
    let rk = param(params, "key")?.split('?').next()?.strip_prefix("/library/metadata/")?.trim_end_matches('/');
    valid(rk).then(|| rk.to_owned())
}

/// A `playMedia`'s key without its own query, cut short of a hostile length.
fn plain_key(params: &Params) -> &str {
    param(params, "key").and_then(|k| k.split('?').next()).filter(|k| k.len() <= 300).unwrap_or_default()
}

/// The controller's queue: `playQueueID`, or the number in `containerKey=/playQueues/7?own=1`.
fn queue(params: &Params) -> Queue {
    let digits = |s: &str| (!s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.to_owned());
    let id = param(params, "playQueueID").and_then(digits).or_else(|| {
        digits(param(params, "containerKey")?.split('?').next()?.strip_prefix("/playQueues/")?)
    });
    Queue { id: id.unwrap_or_default(), item: param(params, "playQueueItemID").and_then(digits).unwrap_or_default() }
}

/// What `path` with `params` asks for. A command that lacks what it needs is [`Request::Ignored`].
fn decode(path: &str, params: &Params) -> Request {
    let act = Request::Act;
    match path {
        "/player/timeline/poll" => Request::Poll {
            wait: param(params, "wait").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")),
        },
        "/player/timeline/subscribe" => Request::Subscribe,
        "/player/timeline/unsubscribe" => Request::Unsubscribe,
        "/player/playback/play" => act(Action::Play),
        "/player/playback/pause" => act(Action::Pause),
        "/player/playback/stop" => act(Action::Stop),
        "/player/playback/stepBack" => act(Action::StepBack),
        "/player/playback/stepForward" => act(Action::StepForward),
        "/player/playback/skipPrevious" => act(Action::Previous),
        "/player/playback/skipNext" => act(Action::Next),
        "/player/playback/seekTo" => millis(params, "offset").map_or(Request::Ignored, |ms| act(Action::SeekTo { ms })),
        // A queue row the controller jumped to: the same as being asked to play that title from the start.
        "/player/playback/skipTo" => rating_key(params).map_or(Request::Ignored, |rk| {
            act(Action::PlayMedia { machine: None, rk, offset_ms: Some(0), queue: queue(params) })
        }),
        "/player/playback/playMedia" => {
            // Music and photos are not played from here: a track has no page to start it from.
            let video = param(params, "type").is_none_or(|t| t.eq_ignore_ascii_case("video"));
            // A channel has no library item until it is tuned, so its address stands for it.
            let key = plain_key(params);
            if video && plx_plex::plex::livetv::parse_channel_key(key).is_some() {
                return act(Action::TuneChannel {
                    machine: param(params, "machineIdentifier").map(str::to_owned), key: key.to_owned() });
            }
            match rating_key(params).filter(|_| video) {
                Some(rk) => act(Action::PlayMedia {
                    machine: param(params, "machineIdentifier").map(str::to_owned),
                    rk,
                    // Plex's phone app sends 0 for a title left half way, so 0 names no position. It costs
                    // the app's "from the beginning", which sends the same 0.
                    offset_ms: millis(params, "offset").filter(|ms| *ms > 0),
                    queue: queue(params),
                }),
                None => Request::Ignored,
            }
        }
        _ => Request::Ignored,
    }
}

/// Read a poll's answer. `own_id` is this device: a command addressed to another player is dropped
/// (the server should never send one). A quiet poll has no commands.
pub(crate) fn parse_envelope(xml: &[u8], own_id: &str) -> Result<Vec<Command>, WireError> {
    let mut rest = std::str::from_utf8(xml).map_err(|_| WireError::Malformed)?;
    let mut container_id = 0;
    let mut commands = Vec::new();
    while let Some((tag, next)) = next_xml_tag(rest)? {
        rest = next;
        let tag = tag.trim();
        let tag = tag.strip_suffix('/').unwrap_or(tag).trim_end();
        let (name, attrs) = tag.split_at(tag.find(char::is_whitespace).unwrap_or(tag.len()));
        match name {
            "MediaContainer" => {
                let attrs = parse_xml_attributes(attrs)?;
                container_id = param(&attrs, "commandID").and_then(|v| v.parse().ok()).unwrap_or(0);
            }
            "Command" => {
                if commands.len() >= MAX_COMMANDS {
                    return Err(WireError::TooLarge);
                }
                commands.extend(command(parse_xml_attributes(attrs)?, container_id, own_id)?);
            }
            _ => {}
        }
    }
    Ok(commands)
}

fn command(attrs: Params, container_id: i64, own_id: &str) -> Result<Option<Command>, WireError> {
    let target = param(&attrs, "X-Plex-Target-Client-Identifier").or_else(|| param(&attrs, "targetClientIdentifier"));
    if target.is_some_and(|t| t != own_id) {
        return Ok(None);
    }
    let command_id = param(&attrs, "commandID").and_then(|v| v.parse::<i64>().ok()).unwrap_or(container_id).max(0);
    let proxy_id = param(&attrs, "id").map_or_else(|| command_id.to_string(), str::to_owned);
    // The path, or the older `type="playback" command="pause"` pair.
    let named = param(&attrs, "context").or_else(|| param(&attrs, "path")).or_else(|| param(&attrs, "command"));
    let (kind, from_kind) = (param(&attrs, "type"), named.is_some_and(|n| !n.starts_with('/')));
    let target = match (named, kind) {
        (Some(path), _) if !from_kind => path.to_owned(),
        (Some(verb), Some(kind)) => format!("/player/{kind}/{verb}"),
        _ => return Err(WireError::Malformed),
    };
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let mut params = parse_query(query)?;
    if let Some(query) = param(&attrs, "query") {
        params.extend(parse_query(query.strip_prefix('?').unwrap_or(query))?);
    }
    for (key, value) in &attrs {
        let envelope = matches!(key.as_str(), "id" | "commandID" | "context" | "path" | "command" | "query" | "deviceName"
            | "clientIdentifier" | "sourceClientIdentifier" | "targetClientIdentifier"
            | "X-Plex-Client-Identifier" | "X-Plex-Target-Client-Identifier") || (from_kind && key == "type");
        if !envelope {
            params.push((normalize_proxy_attr_param(key), value.clone()));
        }
    }
    if params.len() > MAX_QUERY_PARAMS {
        return Err(WireError::TooLarge);
    }
    let key = if path == "/player/playback/playMedia" { plain_key(&params).to_owned() } else { String::new() };
    Ok(Some(Command { proxy_id, command_id, request: decode(path, &params), key }))
}

fn parse_query(raw: &str) -> Result<Params, WireError> {
    raw.split('&').filter(|pair| !pair.is_empty()).map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        Ok((percent_decode(key)?, percent_decode(value)?))
    }).collect()
}

/// `%41` and `+`, as a query spells them.
fn percent_decode(raw: &str) -> Result<String, WireError> {
    let mut out = Vec::with_capacity(raw.len());
    let mut bytes = raw.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'+' => b' ',
            b'%' => {
                let mut hex = || bytes.next().and_then(|b| char::from(b).to_digit(16)).ok_or(WireError::Malformed);
                (hex()? * 16 + hex()?) as u8
            }
            other => other,
        });
    }
    String::from_utf8(out).map_err(|_| WireError::Malformed)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PlayState { #[default] Stopped, Buffering, Playing, Paused }

impl PlayState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Buffering => "buffering",
            Self::Playing => "playing",
            Self::Paused => "paused",
        }
    }
}

/// What the television is playing, as a controller is told it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Readout {
    pub(crate) state: PlayState,
    pub(crate) machine: String,
    pub(crate) rk: String,
    pub(crate) time_ms: i64,
    pub(crate) duration_ms: i64,
    pub(crate) queue: Queue,
    pub(crate) audio_stream: i64,
    pub(crate) subtitle_stream: i64,
    pub(crate) has_previous: bool,
    pub(crate) has_next: bool,
}

impl Readout {
    /// A live channel has no library item behind it: its key is `/livetv/…`.
    fn library_item(&self) -> bool { !self.rk.is_empty() && self.rk.bytes().all(|b| b.is_ascii_digit()) }

    fn controllable(&self) -> String {
        let mut can = vec!["playPause", "stop"];
        if self.library_item() {
            can.extend(["seekTo", "stepBack", "stepForward"]);
        }
        if self.has_previous {
            can.push("skipPrevious");
        }
        if self.has_next {
            can.push("skipNext");
        }
        can.join(",")
    }
}

pub(crate) fn ack_xml(command_id: i64) -> String {
    format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<MediaContainer commandID=\"{command_id}\"/>\n")
}

pub(crate) fn timeline_xml(command_id: i64, r: &Readout) -> String {
    let playing = r.state != PlayState::Stopped;
    let mut video = format!("<Timeline type=\"video\" state=\"{}\" time=\"{}\"", r.state.as_str(), r.time_ms.max(0));
    let mut attr = |name: &str, value: &str| {
        if !value.is_empty() {
            video.push_str(&format!(" {name}=\"{}\"", xml_escape(value)));
        }
    };
    if playing {
        attr("duration", &r.duration_ms.max(0).to_string());
        if r.duration_ms > 0 {
            attr("seekRange", &format!("0-{}", r.duration_ms));
        }
        attr("itemType", "video");
        attr("machineIdentifier", &r.machine);
        if r.library_item() {
            let key = format!("/library/metadata/{}", r.rk);
            attr("providerIdentifier", "com.plexapp.plugins.library");
            attr("ratingKey", &r.rk);
            attr("key", &key);
            // Without a queue, Plex Web takes the item itself for the container.
            attr("containerKey", &if r.queue.id.is_empty() { key.clone() } else { format!("/playQueues/{}", r.queue.id) });
            attr("playQueueID", &r.queue.id);
            attr("playQueueItemID", &r.queue.item);
        }
        attr("mediaIndex", "0");
        attr("partIndex", "0");
        if r.audio_stream > 0 {
            attr("audioStreamID", &r.audio_stream.to_string());
        }
        attr("subtitleStreamID", &r.subtitle_stream.max(0).to_string());
        attr("shuffle", "0");
        attr("repeat", "0");
        attr("controllable", &r.controllable());
    }
    let location = if playing { "fullScreenVideo" } else { "navigation" };
    format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<MediaContainer commandID=\"{command_id}\" location=\"{location}\">\n{video}/>\n\
        <Timeline type=\"music\" state=\"stopped\" time=\"0\"/>\n<Timeline type=\"photo\" state=\"stopped\" time=\"0\"/>\n</MediaContainer>\n")
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let code = ch as u32;
        if code < 0x20 && ch != '\t' && ch != '\n' && ch != '\r' {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn decode_xml_entities(s: &str) -> Result<String, WireError> {
    if !s.contains('&') {
        return Ok(s.to_owned());
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        let semi = after_amp.find(';').ok_or(WireError::Malformed)?;
        let ent = &after_amp[..semi];
        if ent == "amp" {
            out.push('&');
        } else if ent == "lt" {
            out.push('<');
        } else if ent == "gt" {
            out.push('>');
        } else if ent == "quot" {
            out.push('"');
        } else if ent == "apos" {
            out.push('\'');
        } else if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
            let code = u32::from_str_radix(hex, 16).map_err(|_| WireError::Malformed)?;
            let ch = char::from_u32(code).ok_or(WireError::Malformed)?;
            out.push(ch);
        } else if let Some(dec) = ent.strip_prefix('#') {
            let code = dec.parse::<u32>().map_err(|_| WireError::Malformed)?;
            let ch = char::from_u32(code).ok_or(WireError::Malformed)?;
            out.push(ch);
        } else {
            return Err(WireError::Malformed);
        }
        rest = &after_amp[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn is_valid_xml_attr_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}

fn parse_xml_attributes(mut input: &str) -> Result<Vec<(String, String)>, WireError> {
    let mut attrs = Vec::new();
    loop {
        input = input.trim_start();
        if input.is_empty() {
            break;
        }
        let eq = input.find('=').ok_or(WireError::Malformed)?;
        let name = input[..eq].trim();
        if !is_valid_xml_attr_name(name) {
            return Err(WireError::Malformed);
        }
        let after_eq = input[eq + 1..].trim_start();
        let quote = after_eq
            .as_bytes()
            .first()
            .copied()
            .filter(|&q| q == b'"' || q == b'\'')
            .ok_or(WireError::Malformed)?;
        let val_start = &after_eq[1..];
        let close = val_start
            .find(quote as char)
            .ok_or(WireError::Malformed)?;
        let raw_val = &val_start[..close];
        let decoded = decode_xml_entities(raw_val)?;
        attrs.push((name.to_owned(), decoded));
        input = &val_start[close + 1..];
    }
    Ok(attrs)
}

fn next_xml_tag(mut rest: &str) -> Result<Option<(&str, &str)>, WireError> {
    loop {
        let Some(lt) = rest.find('<') else {
            return Ok(None);
        };
        let after_lt = &rest[lt + 1..];
        if let Some(comment_body) = after_lt.strip_prefix("!--") {
            let end = comment_body
                .find("-->")
                .ok_or(WireError::Malformed)?;
            rest = &comment_body[end + 3..];
            continue;
        }
        if let Some(cdata_body) = after_lt.strip_prefix("![CDATA[") {
            let end = cdata_body
                .find("]]>")
                .ok_or(WireError::Malformed)?;
            rest = &cdata_body[end + 3..];
            continue;
        }
        if let Some(pi_body) = after_lt.strip_prefix('?') {
            let end = pi_body
                .find("?>")
                .ok_or(WireError::Malformed)?;
            rest = &pi_body[end + 2..];
            continue;
        }
        // Scan until closing `>`, respecting quoted attributes.
        let bytes = after_lt.as_bytes();
        let mut quote: Option<u8> = None;
        let mut gt: Option<usize> = None;
        for (i, &b) in bytes.iter().enumerate() {
            match quote {
                Some(q) => {
                    if b == q {
                        quote = None;
                    }
                }
                None => {
                    if b == b'"' || b == b'\'' {
                        quote = Some(b);
                    } else if b == b'>' {
                        gt = Some(i);
                        break;
                    }
                }
            }
        }
        let end = gt.ok_or(WireError::Malformed)?;
        return Ok(Some((&after_lt[..end], &after_lt[end + 1..])));
    }
}

fn normalize_proxy_attr_param(key: &str) -> String {
    let Some(rest) = key.strip_prefix("query") else {
        return key.to_owned();
    };
    if rest.is_empty() {
        return key.to_owned();
    }
    match rest.to_ascii_lowercase().as_str() {
        "playqueueid" => "playQueueID".to_owned(),
        "playqueueitemid" => "playQueueItemID".to_owned(),
        "ratingkey" => "ratingKey".to_owned(),
        "containerkey" => "containerKey".to_owned(),
        "machineidentifier" => "machineIdentifier".to_owned(),
        "audiostreamid" => "audioStreamID".to_owned(),
        "subtitlestreamid" => "subtitleStreamID".to_owned(),
        "includemetadata" => "includeMetadata".to_owned(),
        "mediaindex" => "mediaIndex".to_owned(),
        "provideridentifier" => "providerIdentifier".to_owned(),
        "commandid" => "commandID".to_owned(),
        _ => {
            let mut chars = rest.chars();
            match chars.next() {
                Some(first) if first.is_ascii() => {
                    let mut out = String::with_capacity(rest.len());
                    out.push(first.to_ascii_lowercase());
                    out.push_str(chars.as_str());
                    out
                }
                _ => rest.to_owned(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(xml: &str) -> Vec<Command> { parse_envelope(xml.as_bytes(), "tv-1").expect("envelope") }
    fn one(xml: &str) -> Command {
        let mut all = read(xml);
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    /// The shape PMS sends for Plex Web's Play on another device, `queryPlayqueueid` and all.
    #[test]
    fn reads_the_servers_play_media() {
        let c = one(r#"<MediaContainer><Command path="/player/playback/playMedia" commandID="42" clientIdentifier="ctrl" deviceName="Plex Web" queryKey="/library/metadata/99" queryOffset="15000" queryContainerKey="/playQueues/7?own=1" queryPlayqueueid="7" queryMachineIdentifier="m-1" queryProtocol="https" queryAddress="127-0-0-1.abc.plex.direct" queryPort="32400" queryToken="transient-tok" queryType="video"/></MediaContainer>"#);
        assert_eq!((c.proxy_id.as_str(), c.command_id), ("42", 42));
        assert_eq!(c.request, Request::Act(Action::PlayMedia {
            machine: Some("m-1".into()), rk: "99".into(), offset_ms: Some(15_000),
            queue: Queue { id: "7".into(), item: String::new() } }));
    }

    #[test]
    fn a_channel_is_tuned_by_its_address_on_the_server() {
        let play = |attrs: &str| one(&format!(
            r#"<MediaContainer><Command path="/player/playback/playMedia" commandID="1" {attrs}/></MediaContainer>"#));
        let tune = |key: &str| Request::Act(Action::TuneChannel { machine: Some("m-1".into()), key: key.into() });
        let sent = play(r#"queryKey="/livetv/dvrs/18/channels/102" queryType="video" queryMachineidentifier="m-1" queryOffset="0""#);
        assert_eq!(sent.request, tune("/livetv/dvrs/18/channels/102"));
        assert_eq!(sent.key, "/livetv/dvrs/18/channels/102");
        // As one query string the key is encoded once more; its channel keeps its own encoding.
        let sent = play(r#"query="type=video&amp;machineIdentifier=m-1&amp;key=%2Flivetv%2Fdvrs%2F18%2Fchannels%2FABC%252FNews""#);
        assert_eq!(sent.request, tune("/livetv/dvrs/18/channels/ABC%2FNews"));
        assert_eq!(play(r#"queryKey="/livetv/dvrs/18/channels/102" queryType="music""#).request, Request::Ignored);
        assert_eq!(play(r#"queryKey="/livetv/dvrs/18/channels/""#).request, Request::Ignored);
        assert_eq!(play(r#"queryKey="/livetv/sessions/abc""#).request, Request::Ignored);
    }

    #[test]
    fn the_key_told_to_the_log_carries_no_token() {
        let sent = one(r#"<MediaContainer><Command path="/player/playback/playMedia" commandID="1" queryKey="/library/metadata/5?X-Plex-Token=secret"/></MediaContainer>"#);
        assert_eq!(sent.key, "/library/metadata/5");
    }

    #[test]
    fn a_play_resumes_unless_it_names_a_position() {
        let play = |extra: &str| one(&format!(
            r#"<MediaContainer><Command path="/player/playback/playMedia" commandID="1" queryKey="/library/metadata/5"{extra}/></MediaContainer>"#)).request;
        let at = |offset_ms| Request::Act(Action::PlayMedia { machine: None, rk: "5".into(), offset_ms, queue: Queue::default() });
        assert_eq!(play(""), at(None));
        assert_eq!(play(r#" queryOffset="0""#), at(None), "a phone's plain Play sends 0 for a title half watched");
        assert_eq!(play(r#" queryOffset="61000""#), at(Some(61_000)));
    }

    #[test]
    fn what_cannot_be_played_is_ignored_not_guessed() {
        for bad in [
            r#"queryKey="/library/metadata/5" queryType="music""#,
            r#"queryKey="/library/metadata/5" queryType="photo""#,
            r#"queryKey="/playQueues/7""#,
            r#"queryKey="/library/metadata/../5""#,
            r#"queryRatingkey="12a" queryKey="/library/metadata/5""#,
            "",
        ] {
            let c = one(&format!(r#"<MediaContainer><Command path="/player/playback/playMedia" commandID="1" {bad}/></MediaContainer>"#));
            assert_eq!(c.request, Request::Ignored, "{bad}");
        }
        for path in ["/player/playback/setParameters?volume=5", "/player/navigation/moveUp", "/player/playback/seekTo",
            "/player/playback/seekTo?offset=-4", "/player/playback/seekTo?offset=99999999999999999", "/anything"] {
            assert_eq!(one(&format!(r#"<MediaContainer><Command path="{path}" commandID="1"/></MediaContainer>"#)).request,
                Request::Ignored, "{path}");
        }
    }

    #[test]
    fn reads_every_spelling_of_a_command() {
        let xml = r#"<?xml version="1.0"?><MediaContainer commandID="9"><!-- <Command path="/player/playback/stop"/> -->
            <Command id="p1" context="/player/playback/seekTo?offset=12000" clientIdentifier="c"/>
            <Command id="p2" type="timeline" command="poll" wait="1"/>
            <Command commandID="12" path="/player/timeline/poll" query="wait=0&amp;commandID=7"/>
            <Command id="p4" type="playback" command="pause"/>
            <Command path="/player/timeline/subscribe" commandID="5" queryProtocol="ServerProxy"/>
        </MediaContainer>"#;
        let got: Vec<(String, i64, Request)> = read(xml).into_iter().map(|c| (c.proxy_id, c.command_id, c.request)).collect();
        assert_eq!(got, vec![
            ("p1".into(), 9, Request::Act(Action::SeekTo { ms: 12_000 })),
            ("p2".into(), 9, Request::Poll { wait: true }),
            ("12".into(), 12, Request::Poll { wait: false }),
            ("p4".into(), 9, Request::Act(Action::Pause)),
            ("5".into(), 5, Request::Subscribe),
        ]);
    }

    #[test]
    fn a_command_for_another_player_is_dropped_and_a_quiet_poll_is_empty() {
        assert_eq!(read(""), vec![]);
        assert_eq!(read("<MediaContainer/>"), vec![]);
        assert_eq!(read(r#"<MediaContainer><Command path="/player/playback/stop" commandID="1" targetClientIdentifier="tv-2"/></MediaContainer>"#), vec![]);
        assert_eq!(read(r#"<MediaContainer><Command path="/player/playback/stop" commandID="1" targetClientIdentifier="tv-1"/></MediaContainer>"#).len(), 1);
    }

    #[test]
    fn a_broken_or_endless_envelope_is_refused() {
        for bad in ["<Command", r#"<Command path="/player/playback/play"#, r#"<Command path=x/>"#, "<Command/>",
            r#"<Command path="/player/playback/seekTo?offset=%zz"/>"#, r#"<Command path="&bogus;"/>"#] {
            assert_eq!(parse_envelope(bad.as_bytes(), "tv-1"), Err(WireError::Malformed), "{bad}");
        }
        assert_eq!(parse_envelope(b"\xff\xfe", "tv-1"), Err(WireError::Malformed));
        let many = r#"<Command path="/player/playback/play" commandID="1"/>"#.repeat(MAX_COMMANDS + 1);
        assert_eq!(parse_envelope(many.as_bytes(), "tv-1"), Err(WireError::TooLarge));
    }

    #[test]
    fn the_timeline_tells_a_controller_what_it_can_do() {
        let r = Readout { state: PlayState::Paused, machine: "m-1".into(), rk: "99".into(), time_ms: 61_000, duration_ms: 90_000,
            queue: Queue { id: "7".into(), item: "70".into() }, audio_stream: 3, has_next: true, ..Default::default() };
        let xml = timeline_xml(4, &r);
        for part in [r#"commandID="4""#, r#"location="fullScreenVideo""#, r#"type="video" state="paused" time="61000""#,
            r#"seekRange="0-90000""#, r#"containerKey="/playQueues/7""#, r#"key="/library/metadata/99""#, r#"ratingKey="99""#,
            r#"playQueueItemID="70""#, r#"controllable="playPause,stop,seekTo,stepBack,stepForward,skipNext""#] {
            assert!(xml.contains(part), "{part} missing: {xml}");
        }
    }

    #[test]
    fn a_stopped_player_and_a_live_channel_claim_no_library_item() {
        let stopped = timeline_xml(0, &Readout::default());
        assert!(stopped.contains(r#"location="navigation""#) && !stopped.contains("ratingKey"), "{stopped}");
        let live = timeline_xml(0, &Readout { state: PlayState::Playing, rk: "/livetv/sessions/a&b".into(), ..Default::default() });
        assert!(!live.contains("ratingKey") && live.contains(r#"controllable="playPause,stop""#), "{live}");
    }
}
