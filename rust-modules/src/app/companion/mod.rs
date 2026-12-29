//! Amber: **remote play** — Amber is a player a Plex app can start and steer (Plex Web's "Play on",
//! the phone app's cast button).
//!
//! Nothing on the network reaches the television. `adapters::companion` keeps a request open to the
//! household's own Plex server, which hands over whatever a controller sends to this device
//! (`plx_plex::plex::companion`). [`wire`] reads and writes the messages, [`machine`] decides who is told
//! what, and this module is where they meet the app, once a frame:
//!
//! * a title goes to the launch-link door (`app::deeplink`), which leaves what is playing, lands on
//!   Home and plays it, so a remote start and one from another app on the television are one path;
//! * a live channel goes through the same door and is handed to the guide's own tune (`app::livetv`);
//! * play, pause, stop, seek and skip are the player's own requests (`PlayerReq`), the ones its keys ask.
//!
//! It works while Amber is on screen. In the background the request is dropped, as every other socket is,
//! and Amber leaves the controllers' lists of players that answer. `docs/remote-play.md` is the overview.

pub(crate) mod machine;
pub(crate) mod wire;

use plx_appkit::player_hud::command::{HudCommand, SeekBy, SeekDir};
use plx_machine::machine::{Fx, MachineId};
use plx_playback_contract::readout::PlaybackState;
use plx_screens::registry::{AppFx, PlayerReq};

use self::machine::{Machine, Out};
use self::wire::{Action, PlayState, Queue, Readout};
use super::adapters::companion::Connection;
use super::deeplink;

/// How often the connection is checked against the signed-in server.
const CHECK_MS: u32 = 1_000;

#[derive(Default)]
pub(crate) struct Remote {
    machine: Machine,
    connection: Option<Connection>,
    next_check: Option<u32>,
}

impl Remote {
    /// The screen is going: hang up, so the server stops handing commands to an app nobody sees.
    pub(crate) fn suspend(&mut self) {
        self.connection = None;
        self.next_check = None;
        self.machine.reset();
    }

    /// Keep one connection, to the server this account owns, under the credential it has now.
    fn connect(&mut self, now: u32) {
        if self.next_check.is_some_and(|at| now.wrapping_sub(at) >= u32::MAX / 2) {
            return;
        }
        self.next_check = Some(now.wrapping_add(CHECK_MS));
        if self.connection.as_ref().is_some_and(Connection::stands) {
            return;
        }
        if self.connection.take().is_some() {
            self.machine.reset();
        }
        self.connection = Connection::open();
    }
}

/// The player request a transport command is, `None` for a title to open or a channel to tune.
fn request(action: &Action) -> Option<PlayerReq> {
    let step = |dir| PlayerReq::Command(HudCommand::Seek(SeekBy::Setting(dir)));
    Some(match action {
        Action::PlayMedia { .. } | Action::TuneChannel { .. } => return None,
        Action::Play => PlayerReq::Transport(Some(true)),
        Action::Pause => PlayerReq::Transport(Some(false)),
        Action::Stop => PlayerReq::Exit,
        // The twin that leaves a paused film paused, as moving the bar does.
        Action::SeekTo { ms } => PlayerReq::CommitSeek(ms.saturating_mul(1_000_000)),
        Action::StepBack => step(SeekDir::Back),
        Action::StepForward => step(SeekDir::Forward),
        Action::Previous => PlayerReq::Command(HudCommand::Previous),
        Action::Next => PlayerReq::Command(HudCommand::Next),
    })
}

fn play_state(state: PlaybackState, paused: bool) -> PlayState {
    match state {
        PlaybackState::Idle | PlaybackState::Error => PlayState::Stopped,
        PlaybackState::Paused => PlayState::Paused,
        _ if paused => PlayState::Paused,
        PlaybackState::Playing => PlayState::Playing,
        PlaybackState::Resolving | PlaybackState::Connecting | PlaybackState::Buffering | PlaybackState::Seeking => PlayState::Buffering,
    }
}

/// The server a title asked for is on, as the launch link names one: `None` is the signed-in server.
/// While the relaying server's id (`own`) is not learned, a name the roster does not know is taken to be it.
fn server_of(named: Option<String>, own: &str, known: impl Fn(&str) -> bool) -> Option<String> {
    let own_known = !own.is_empty();
    named.filter(|id| !id.is_empty() && (own_known || known(id))).or_else(|| own_known.then(|| own.to_owned()))
}

/// What the player shows now. A channel left playing in the guide's box is not the player's.
fn readout(app: &super::App) -> Readout {
    let ps = &app.player.session;
    if super::bridge::player(&app.pages).is_none() {
        return Readout::default();
    }
    let state = play_state(plx_media::player::state(ps), super::lifecycle::viewer_paused_for(ps, &app.adapters.player));
    if state == PlayState::Stopped {
        return Readout::default();
    }
    let (has_previous, has_next) = plx_media::route::queue_neighbors(ps);
    Readout {
        state,
        machine: plx_plex::plex::client_for(plx_media::route::cur_sid(ps)).map(|c| c.machine_id().to_owned()).unwrap_or_default(),
        rk: plx_media::route::cur_rk(ps),
        time_ms: super::playback::intended_pos(ps) / 1_000_000,
        duration_ms: super::playback::dur(ps).unwrap_or(0) / 1_000_000,
        queue: Queue { id: plx_media::route::pq_id(ps), item: plx_media::route::pq_item_id(ps) },
        audio_stream: plx_media::route::cur_audio_sid(ps),
        subtitle_stream: plx_media::route::cur_sub_sid(ps),
        has_previous,
        has_next,
    }
}

/// Take what controllers sent since the last frame. Run before the launch link's own frame, so a
/// title asked for starts on its way in this one. `enabled` is false for a recording or a replay.
pub(crate) fn receive(app: &mut super::App, enabled: bool, stands: bool, now: u32) {
    if !enabled || !app.window_activity.allow_present(true) {
        return;
    }
    app.companion.connect(now);
    let Some(connection) = &app.companion.connection else { return };
    let commands = connection.take();
    if commands.is_empty() {
        return;
    }
    let machine = connection.machine().to_owned();
    let shown = readout(app);
    let mut out = Vec::new();
    for command in commands {
        app.companion.machine.command(command, &machine, now, &shown, &mut out);
    }
    for act in deliver(app, out) {
        plx_base::eventlog::log(&format!("remote: {act:?}"));
        if act == Action::Stop {
            // Also what is only on its way: a channel being tuned, a title waiting for its server.
            app.deeplink.forget();
            super::livetv::cancel_tune();
        }
        match (request(&act), act) {
            (_, Action::PlayMedia { machine: named, rk, offset_ms, .. }) => {
                let known = |id: &str| plx_plex::plex::id_of_machine(id).is_some();
                let link = deeplink::Link {
                    server: server_of(named, &machine, known), rk, action: deeplink::Action::Play, start_ms: offset_ms };
                deeplink::arrive(&mut app.pages, &mut app.deeplink, &mut app.menu_play_await, link, stands, now);
            }
            (_, Action::TuneChannel { machine: named, key }) => {
                let known = |id: &str| plx_plex::plex::id_of_machine(id).is_some();
                let link = deeplink::Link {
                    server: server_of(named, &machine, known), rk: key, action: deeplink::Action::Tune, start_ms: None };
                deeplink::arrive(&mut app.pages, &mut app.deeplink, &mut app.menu_play_await, link, stands, now);
            }
            (Some(req), _) if super::bridge::player(&app.pages).is_some() => {
                app.pages.emit(MachineId::Nav, Fx::App(AppFx::Player(req)));
            }
            _ => {}
        }
    }
}

/// Tell whoever is due, once the frame's play decisions are made.
pub(crate) fn tell(app: &mut super::App, now: u32) {
    if app.companion.connection.is_none() || !app.companion.machine.listening() {
        return;
    }
    let shown = readout(app);
    let busy = !app.deeplink.is_idle() || app.menu_play_await.is_some() || super::livetv::tune_in_flight();
    let mut out = Vec::new();
    app.companion.machine.frame(now, &shown, busy, &mut out);
    deliver(app, out);
}

/// Send the messages; what is left to perform comes back.
fn deliver(app: &super::App, out: Vec<Out>) -> Vec<Action> {
    let mut acts = Vec::new();
    for message in out {
        match (message, &app.companion.connection) {
            (Out::Act(action), _) => acts.push(action),
            (message, Some(connection)) => connection.send(message),
            _ => {}
        }
    }
    acts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transport_command_is_the_request_the_remotes_key_makes() {
        assert_eq!(request(&Action::Pause), Some(PlayerReq::Transport(Some(false))));
        assert_eq!(request(&Action::Play), Some(PlayerReq::Transport(Some(true))));
        assert_eq!(request(&Action::Stop), Some(PlayerReq::Exit));
        assert_eq!(request(&Action::SeekTo { ms: 61_000 }), Some(PlayerReq::CommitSeek(61_000_000_000)));
        assert_eq!(request(&Action::Next), Some(PlayerReq::Command(HudCommand::Next)));
        assert_eq!(request(&Action::PlayMedia { machine: None, rk: "1".into(), offset_ms: None, queue: Queue::default() }), None);
    }

    /// A stored session's server is signed in to by address and learns its id later, or never (a sign-in
    /// with no roster). A title asked for before that must not wait for an id nothing carries.
    #[test]
    fn a_title_is_found_before_the_servers_id_is_learned() {
        let of = |named: Option<&str>, own: &str| server_of(named.map(str::to_owned), own, |id| id == "friend");
        assert_eq!(of(None, "own").as_deref(), Some("own"));
        assert_eq!(of(Some("own"), "own").as_deref(), Some("own"));
        assert_eq!(of(Some("late"), "own").as_deref(), Some("late"), "a share still being discovered is waited for");
        assert_eq!(of(None, ""), None);
        assert_eq!(of(Some("own"), ""), None);
        assert_eq!(of(Some(""), ""), None);
        assert_eq!(of(Some("friend"), "").as_deref(), Some("friend"));
    }

    /// A seek or a rebuffer while the viewer has it paused is still paused, and a failed play is over.
    #[test]
    fn the_state_told_is_the_one_the_viewer_sees() {
        for (state, paused, told) in [
            (PlaybackState::Playing, false, PlayState::Playing),
            (PlaybackState::Playing, true, PlayState::Paused),
            (PlaybackState::Seeking, true, PlayState::Paused),
            (PlaybackState::Resolving, false, PlayState::Buffering),
            (PlaybackState::Paused, false, PlayState::Paused),
            (PlaybackState::Error, true, PlayState::Stopped),
            (PlaybackState::Idle, false, PlayState::Stopped),
        ] {
            assert_eq!(play_state(state, paused), told, "{state:?} paused={paused}");
        }
    }
}
