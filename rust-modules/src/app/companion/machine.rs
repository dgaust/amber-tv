//! Amber: **remote play's memory** — who is watching this television from a phone, and what they were
//! last told. Pure: commands and the frame's facts in, messages and actions out ([`Out`]).
//!
//! Two rules keep a controller's screen steady. After it asks for something, nothing is pushed until the
//! player shows the change or [`SETTLE_MS`] pass, so a stale state is never sent as the answer to the new
//! command. And from a title being asked for until it plays, the television is "buffering" that title:
//! the old film is stopped on the way, and Plex Web closes its player and drops its queue on a stop.

use super::wire::{ack_xml, timeline_xml, Action, Command, PlayState, Queue, Readout, Request};

/// How often a playing position is sent, and a paused or stopped one.
const PUSH_PLAYING_MS: u32 = 1_000;
const PUSH_IDLE_MS: u32 = 5_000;
/// How long an action may take to show before the state is sent as it stands.
const SETTLE_MS: u32 = 2_000;
/// The longest a waiting poll is held. The server gives up on a silent player after about 20 s.
const HOLD_MS: u32 = 15_000;
/// Two polls per controller is already unusual; past this the oldest is answered.
const MAX_WAITERS: usize = 8;
/// A position this far from where the last one leads is a seek.
const SEEK_EDGE_MS: i64 = 1_500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Out {
    /// Answer the command the server handed over under this id.
    Reply { proxy_id: String, xml: String },
    /// Tell every controller behind the server.
    Timeline { command_id: i64, xml: String },
    Act(Action),
}

struct Waiter { proxy_id: String, command_id: i64, deadline: u32 }

/// A title a controller asked for, until something else plays.
struct Asked {
    machine: String,
    rk: String,
    at_ms: i64,
    queue: Queue,
    step: Step,
    /// When nothing was working towards it any more.
    idle_since: Option<u32>,
}

#[derive(PartialEq, Eq)]
enum Step { /// What played before is still up.
    Leaving, Opening, Playing }

#[derive(Default)]
pub(crate) struct Machine {
    /// The command id the subscription's pushes carry; `None` when nobody subscribed.
    subscription: Option<i64>,
    waiters: Vec<Waiter>,
    asked: Option<Asked>,
    told: Readout,
    told_at: u32,
    settle_until: Option<u32>,
}

fn reached(now: u32, deadline: u32) -> bool { now.wrapping_sub(deadline) < u32::MAX / 2 }

impl Machine {
    /// Is anyone to be told anything? The frame reads the player only then.
    pub(crate) fn listening(&self) -> bool {
        self.subscription.is_some() || !self.waiters.is_empty() || self.asked.is_some()
    }

    /// The connection to the server is gone, and with it everyone behind it.
    pub(crate) fn reset(&mut self) { *self = Self::default(); }

    /// One command, with what the player shows now. `own_machine` is the server that relayed it.
    pub(crate) fn command(&mut self, command: Command, own_machine: &str, now: u32, shown: &Readout, out: &mut Vec<Out>) {
        let Command { proxy_id, command_id, request, .. } = command;
        let shown = self.view(shown, true, now);
        match request {
            Request::Poll { wait: false } => out.push(Out::Reply { proxy_id, xml: timeline_xml(command_id, &shown) }),
            Request::Poll { wait: true } => {
                if self.waiters.len() >= MAX_WAITERS {
                    let old = self.waiters.remove(0);
                    out.push(Out::Reply { xml: timeline_xml(old.command_id, &shown), proxy_id: old.proxy_id });
                }
                if !self.listening() {
                    self.tell(&shown, now);
                }
                self.waiters.push(Waiter { proxy_id, command_id, deadline: now.wrapping_add(HOLD_MS) });
            }
            Request::Subscribe => {
                self.subscription = Some(command_id);
                out.push(Out::Reply { proxy_id, xml: ack_xml(command_id) });
                out.push(Out::Timeline { command_id, xml: timeline_xml(command_id, &shown) });
                self.tell(&shown, now);
            }
            Request::Unsubscribe => {
                self.subscription = None;
                out.push(Out::Reply { proxy_id, xml: ack_xml(command_id) });
            }
            Request::Ignored => out.push(Out::Reply { proxy_id, xml: ack_xml(command_id) }),
            Request::Act(action) => {
                out.push(Out::Reply { proxy_id, xml: ack_xml(command_id) });
                if let Some(id) = &mut self.subscription {
                    *id = (*id).max(command_id);
                }
                self.settle_until = Some(now.wrapping_add(SETTLE_MS));
                let step = if shown.state == PlayState::Stopped { Step::Opening } else { Step::Leaving };
                match &action {
                    Action::TuneChannel { machine, key } => {
                        self.asked = Some(Asked {
                            machine: machine.clone().unwrap_or_else(|| own_machine.to_owned()),
                            rk: key.clone(), at_ms: 0, queue: Queue::default(), step, idle_since: None,
                        });
                    }
                    Action::PlayMedia { machine, rk, offset_ms, queue } => {
                        self.asked = Some(Asked {
                            machine: machine.clone().unwrap_or_else(|| own_machine.to_owned()),
                            rk: rk.clone(),
                            at_ms: offset_ms.unwrap_or(0),
                            queue: queue.clone(),
                            step,
                            idle_since: None,
                        });
                    }
                    Action::Stop => self.asked = None,
                    _ => {}
                }
                out.push(Out::Act(action));
            }
        }
    }

    /// One frame: tell whoever is due. `busy` says the app is still on its way to a title it was asked for.
    pub(crate) fn frame(&mut self, now: u32, shown: &Readout, busy: bool, out: &mut Vec<Out>) {
        let shown = self.view(shown, busy, now);
        let changed = self.changed(&shown, now);
        if let Some(until) = self.settle_until {
            if !changed && !reached(now, until) {
                return;
            }
            self.settle_until = None;
        }
        let mut told = changed;
        self.waiters.retain(|w| {
            let due = changed || reached(now, w.deadline);
            if due {
                told = true;
                out.push(Out::Reply { proxy_id: w.proxy_id.clone(), xml: timeline_xml(w.command_id, &shown) });
            }
            !due
        });
        if let Some(command_id) = self.subscription {
            let every = match shown.state {
                PlayState::Playing | PlayState::Buffering => PUSH_PLAYING_MS,
                PlayState::Paused | PlayState::Stopped => PUSH_IDLE_MS,
            };
            if changed || reached(now, self.told_at.wrapping_add(every)) {
                told = true;
                out.push(Out::Timeline { command_id, xml: timeline_xml(command_id, &shown) });
            }
        }
        if told {
            self.tell(&shown, now);
        }
    }

    fn tell(&mut self, shown: &Readout, now: u32) {
        self.told = shown.clone();
        self.told_at = now;
    }

    /// Anything but the position moving on by itself.
    fn changed(&self, shown: &Readout, now: u32) -> bool {
        let ran = if self.told.state == PlayState::Playing { i64::from(now.wrapping_sub(self.told_at)) } else { 0 };
        let jumped = (shown.time_ms - self.told.time_ms - ran).abs() > SEEK_EDGE_MS;
        let same = Readout { time_ms: self.told.time_ms, ..shown.clone() } == self.told;
        !same || (jumped && shown.state != PlayState::Stopped)
    }

    /// What controllers are shown: the player's own state, except while a title asked for is on its way.
    fn view(&mut self, shown: &Readout, busy: bool, now: u32) -> Readout {
        let Some(asked) = &mut self.asked else { return shown.clone() };
        let stopped = shown.state == PlayState::Stopped;
        match asked.step {
            Step::Leaving if stopped => asked.step = Step::Opening,
            Step::Opening if !stopped => {
                asked.step = Step::Playing;
                // A show was asked for and an episode of it plays: the episode is the title now.
                asked.rk.clone_from(&shown.rk);
            }
            _ => {}
        }
        if asked.step == Step::Playing {
            if stopped || shown.rk != asked.rk {
                self.asked = None;
                return shown.clone();
            }
            let queue = if asked.queue.id.is_empty() { shown.queue.clone() } else { asked.queue.clone() };
            return Readout { queue, ..shown.clone() };
        }
        // Nothing is working towards it any more: it did not open.
        if busy {
            asked.idle_since = None;
        } else if reached(now, asked.idle_since.get_or_insert(now).wrapping_add(SETTLE_MS)) {
            self.asked = None;
            return shown.clone();
        }
        Readout {
            state: PlayState::Buffering,
            machine: asked.machine.clone(),
            rk: asked.rk.clone(),
            time_ms: asked.at_ms,
            queue: asked.queue.clone(),
            ..Readout::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(id: i64, request: Request) -> Command { Command { proxy_id: format!("p{id}"), command_id: id, request, key: String::new() } }
    fn playing(rk: &str, time_ms: i64) -> Readout {
        Readout { state: PlayState::Playing, machine: "m".into(), rk: rk.into(), time_ms, duration_ms: 90_000,
            queue: Queue { id: "1".into(), item: "2".into() }, ..Default::default() }
    }
    fn send(m: &mut Machine, id: i64, request: Request, now: u32, shown: &Readout) -> Vec<Out> {
        let mut out = Vec::new();
        m.command(cmd(id, request), "own", now, shown, &mut out);
        out
    }
    fn frame(m: &mut Machine, now: u32, shown: &Readout, busy: bool) -> Vec<Out> {
        let mut out = Vec::new();
        m.frame(now, shown, busy, &mut out);
        out
    }
    fn play(rk: &str) -> Request {
        Request::Act(Action::PlayMedia { machine: None, rk: rk.into(), offset_ms: Some(5_000),
            queue: Queue { id: "70".into(), item: String::new() } })
    }
    /// The one timeline in `out`: its command id and XML.
    fn told(out: &[Out]) -> (i64, &str) {
        match out { [Out::Timeline { command_id, xml }] => (*command_id, xml), other => panic!("{other:?}") }
    }

    #[test]
    fn a_subscriber_hears_at_once_then_every_second_while_it_plays() {
        let mut m = Machine::default();
        let out = send(&mut m, 5, Request::Subscribe, 100, &playing("9", 1_000));
        assert!(matches!(&out[..], [Out::Reply { proxy_id, .. }, Out::Timeline { command_id: 5, .. }] if proxy_id == "p5"), "{out:?}");
        assert_eq!(frame(&mut m, 600, &playing("9", 1_500), false), vec![]);
        assert_eq!(told(&frame(&mut m, 1_100, &playing("9", 2_000), false)).0, 5);
        send(&mut m, 6, Request::Unsubscribe, 1_200, &playing("9", 2_100));
        assert!(!m.listening());
        assert_eq!(frame(&mut m, 9_000, &playing("9", 9_900), false), vec![]);
    }

    /// The film stops on the way to a channel, and the channel takes seconds to tune: neither is told as
    /// "stopped". A channel has no library key to tell.
    #[test]
    fn a_channel_is_buffering_from_the_ask_until_it_plays() {
        let mut m = Machine::default();
        send(&mut m, 1, Request::Subscribe, 0, &playing("9", 1_000));
        send(&mut m, 2, Request::Act(Action::TuneChannel { machine: None, key: "/livetv/dvrs/18/channels/102".into() }),
            100, &playing("9", 1_100));
        for now in [200, 3_000, 9_000] {
            let out = frame(&mut m, now, &Readout::default(), true);
            if let [Out::Timeline { xml, .. }] = &out[..] {
                assert!(xml.contains(r#"type="video" state="buffering""#) && !xml.contains("ratingKey") && !xml.contains(" key="), "{xml}");
            }
        }
        let live = Readout { rk: "/livetv/sessions/abc".into(), ..playing("9", 2_000) };
        let out = frame(&mut m, 9_100, &live, false);
        assert!(told(&out).1.contains(r#"state="playing""#), "{out:?}");
    }

    #[test]
    fn a_seek_or_a_pause_is_told_at_once() {
        let mut m = Machine::default();
        send(&mut m, 1, Request::Subscribe, 0, &playing("9", 1_000));
        assert!(told(&frame(&mut m, 100, &playing("9", 40_000), false)).1.contains(r#"time="40000""#));
        let paused = Readout { state: PlayState::Paused, ..playing("9", 40_100) };
        assert!(told(&frame(&mut m, 200, &paused, false)).1.contains(r#"state="paused""#));
        assert_eq!(frame(&mut m, 4_000, &paused, false), vec![], "a paused film does not move");
    }

    #[test]
    fn the_answer_to_a_command_waits_for_the_player_to_show_it() {
        let mut m = Machine::default();
        send(&mut m, 1, Request::Subscribe, 0, &playing("9", 0));
        let out = send(&mut m, 2, Request::Act(Action::Pause), 1_000, &playing("9", 1_000));
        assert!(matches!(&out[..], [Out::Reply { .. }, Out::Act(Action::Pause)]), "{out:?}");
        assert_eq!(frame(&mut m, 1_500, &playing("9", 1_500), false), vec![], "still playing: not the answer");
        let paused = Readout { state: PlayState::Paused, ..playing("9", 1_600) };
        assert_eq!(told(&frame(&mut m, 1_600, &paused, false)).0, 2);
        // …and one that changes nothing is answered as things stand.
        send(&mut m, 3, Request::Act(Action::Pause), 2_000, &paused);
        assert_eq!(frame(&mut m, 3_900, &paused, false), vec![]);
        assert_eq!(frame(&mut m, 7_000, &paused, false).len(), 1);
    }

    #[test]
    fn a_waiting_poll_is_answered_by_a_change_or_in_time() {
        let mut m = Machine::default();
        let shown = Readout::default();
        assert_eq!(send(&mut m, 1, Request::Poll { wait: true }, 0, &shown), vec![]);
        assert_eq!(frame(&mut m, 14_999, &shown, false), vec![]);
        assert!(matches!(&frame(&mut m, 15_000, &shown, false)[..], [Out::Reply { proxy_id, .. }] if proxy_id == "p1"));
        send(&mut m, 2, Request::Poll { wait: true }, 16_000, &shown);
        assert!(matches!(&frame(&mut m, 16_100, &playing("9", 0), false)[..], [Out::Reply { proxy_id, .. }] if proxy_id == "p2"));
        assert!(!m.listening());
    }

    /// The film before it stops on the way: a controller must not hear that as the end.
    #[test]
    fn a_title_asked_for_is_buffering_until_it_plays_under_the_controllers_queue() {
        let mut m = Machine::default();
        send(&mut m, 1, Request::Subscribe, 0, &playing("9", 0));
        send(&mut m, 2, play("20"), 100, &playing("9", 100));
        for (now, shown) in [(200, playing("9", 200)), (900, Readout::default())] {
            let out = frame(&mut m, now, &shown, true);
            assert!(out.iter().all(|o| matches!(o, Out::Timeline { command_id: 2, xml }
                if xml.contains(r#"state="buffering""#) && xml.contains(r#"ratingKey="20""#) && xml.contains("/playQueues/70"))), "{out:?}");
        }
        let out = frame(&mut m, 2_000, &playing("20", 5_000), false);
        let xml = told(&out).1;
        assert!(xml.contains(r#"state="playing""#) && xml.contains(r#"playQueueID="70""#), "{xml}");
        // The next episode is Amber's own queue again.
        assert!(told(&frame(&mut m, 2_100, &playing("21", 0), false)).1.contains(r#"playQueueID="1""#));
    }

    #[test]
    fn asking_again_for_the_title_that_plays_is_not_mistaken_for_it_playing() {
        let mut m = Machine::default();
        send(&mut m, 1, Request::Subscribe, 0, &playing("20", 50_000));
        send(&mut m, 2, play("20"), 100, &playing("20", 50_100));
        assert!(told(&frame(&mut m, 200, &playing("20", 50_200), true)).1.contains("buffering"));
        frame(&mut m, 300, &Readout::default(), true);
        assert!(told(&frame(&mut m, 900, &playing("20", 5_000), false)).1.contains(r#"state="playing""#));
    }

    #[test]
    fn a_title_that_never_opens_ends_as_stopped() {
        let mut m = Machine::default();
        send(&mut m, 1, Request::Subscribe, 0, &Readout::default());
        send(&mut m, 2, play("20"), 100, &Readout::default());
        assert!(told(&frame(&mut m, 200, &Readout::default(), true)).1.contains("buffering"));
        frame(&mut m, 5_000, &Readout::default(), false);
        assert!(told(&frame(&mut m, 7_000, &Readout::default(), false)).1.contains(r#"location="navigation""#));
        assert!(m.asked.is_none());
    }
}
