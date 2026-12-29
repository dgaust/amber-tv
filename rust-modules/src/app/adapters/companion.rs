//! Amber: the threads behind remote play (`app::companion`). One holds the request the server answers
//! with a controller's commands; one sends the replies and the state, so neither ever waits on the other
//! nor the frame on either. Both end when the [`Connection`] is dropped.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use plx_base::window::Window;
use plx_plex::plex::companion::{proxy_server, PollEnd};
use plx_plex::plex::{Client, ClientKey, ServerId};

use crate::app::companion::machine::Out;
use crate::app::companion::wire::{parse_envelope, Command};

const BACKOFF: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// An answer with nothing in it that came back this fast was not a held request.
const HELD: Duration = Duration::from_millis(500);
/// How soon a failed registration with plex.tv is tried again.
const REGISTER_AGAIN: Duration = Duration::from_secs(600);

pub(crate) struct Connection {
    sid: ServerId,
    key: ClientKey,
    machine: String,
    cancel: Arc<AtomicBool>,
    inbox: mpsc::Receiver<Command>,
    outbox: mpsc::Sender<Out>,
}

impl Drop for Connection {
    fn drop(&mut self) { self.cancel.store(true, Ordering::Relaxed); }
}

impl Connection {
    /// Hold a connection to the household's own server; `None` when there is none to ask.
    pub(crate) fn open() -> Option<Self> {
        let sid = proxy_server()?;
        let client = plx_plex::plex::client_for(sid)?;
        let session = plx_plex::plex::session::peek_settled()?;
        let cancel = Arc::new(AtomicBool::new(false));
        let (commands, inbox) = mpsc::channel();
        let (outbox, messages) = mpsc::channel();
        let connection = Self { sid, key: ClientKey::of(client), machine: client.machine_id().to_owned(), cancel, inbox, outbox };
        let cancel = connection.cancel.clone();
        let started = plx_base::task::spawn_off_frame("remote-send", move |off| send(off, client, &messages))
            && plx_base::task::spawn_off_frame("remote-poll", move |off| {
                let account = (!session.account_token.is_empty()).then_some((session.client_id.as_str(), session.account_token.as_str()));
                poll(off, client, account, &cancel, &commands);
            });
        started.then_some(connection)
    }

    /// Is this still the server to ask, under the credential it has now?
    pub(crate) fn stands(&self) -> bool {
        proxy_server() == Some(self.sid)
            && plx_plex::plex::client_for(self.sid).is_some_and(|c| ClientKey::of(c) == self.key)
    }

    pub(crate) fn machine(&self) -> &str { &self.machine }

    pub(crate) fn take(&self) -> Vec<Command> { self.inbox.try_iter().collect() }

    pub(crate) fn send(&self, message: Out) { let _ = self.outbox.send(message); }
}

/// Every reply in order; of the states waiting behind a slow one, only the last.
fn send(off: &plx_base::task::OffFrame, client: &Client, messages: &mpsc::Receiver<Out>) {
    while let Ok(first) = messages.recv() {
        let mut state = None;
        for message in std::iter::once(first).chain(messages.try_iter()) {
            match message {
                Out::Reply { proxy_id, xml } => {
                    if !client.companion_reply(off, &proxy_id, &xml) {
                        plx_base::eventlog::log("remote: a reply was not accepted");
                    }
                }
                Out::Timeline { command_id, xml } => state = Some((command_id, xml)),
                Out::Act(_) => {}
            }
        }
        if let Some((command_id, xml)) = state {
            client.companion_timeline(off, command_id, &xml);
        }
    }
}

fn poll(
    off: &plx_base::task::OffFrame,
    client: &Client,
    account: Option<(&str, &str)>,
    cancel: &AtomicBool,
    commands: &mpsc::Sender<Command>,
) {
    let mut poll_id = 0u32;
    let mut backoff = BACKOFF;
    let mut up = false;
    let mut registered = false;
    let mut register_held: Option<Window> = None;
    while !cancel.load(Ordering::Relaxed) {
        // plex.tv is told once the server has answered: a player it lists has to be reachable.
        // It is listed by the server's id; learning one replaces the client, and with it this connection.
        let due = up && !registered && !client.machine_id().is_empty() && !register_held.as_ref().is_some_and(Window::is_open);
        if let Some((client_id, token)) = account.filter(|_| due) {
            registered = plx_plex::plex::account::AccountClient::new(client_id, Some(token)).register_player(client.machine_id());
            plx_base::eventlog::log(if registered { "remote: listed as a player" } else { "remote: not listed as a player; trying again later" });
            register_held = Some(Window::start(REGISTER_AGAIN));
        }
        let quick = Window::start(HELD);
        let end = client.companion_poll(off, poll_id, cancel);
        let wait = match end {
            PollEnd::Cancelled => return,
            PollEnd::Answered(body) => {
                if !up {
                    plx_base::eventlog::log("remote: ready for play commands");
                }
                up = true;
                backoff = BACKOFF;
                poll_id = poll_id.wrapping_add(1);
                match parse_envelope(&body, client.companion_id()) {
                    Ok(found) if !found.is_empty() => {
                        for command in found {
                            if !command.key.is_empty() {
                                plx_base::eventlog::log(&format!("remote: playMedia key={}", command.key));
                            }
                            if commands.send(command).is_err() {
                                return;
                            }
                        }
                        plx_machine::present::wake_from_worker();
                        Duration::ZERO
                    }
                    Ok(_) if !quick.is_open() => Duration::ZERO,
                    Ok(_) => BACKOFF,
                    Err(error) => {
                        plx_base::eventlog::log(&format!("remote: a command could not be read ({error:?})"));
                        BACKOFF
                    }
                }
            }
            PollEnd::Status(_) | PollEnd::Failed => {
                if up || backoff == BACKOFF {
                    plx_base::eventlog::log(&format!("remote: the server did not take the request ({end:?})"));
                }
                up = false;
                let wait = backoff;
                backoff = (backoff * 2).min(MAX_BACKOFF);
                wait
            }
        };
        let pause = Window::start(wait);
        while pause.is_open() && !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
