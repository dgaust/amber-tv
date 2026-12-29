//! Amber: **remote play, the server's side of it** — how a Plex app on a phone or in a browser reaches
//! this television.
//!
//! A controller never dials the TV. It sends `/player/*` to the Plex Media Server, naming this device,
//! and the server hands the command to whoever is holding a [`Client::companion_poll`] open under that
//! identity. The answer goes back with [`Client::companion_reply`], and what is playing is pushed with
//! [`Client::companion_timeline`]. Nothing here listens on the network.
//!
//! The wire details follow upstream's measurements against PMS 1.43.x (plyn-tv/plyn #1700, #1703):
//!
//! * the poll carries the identity headers and `wait=1`, and the server holds it for up to about 30 s;
//! * a reply is `POST /player/proxy/response?commandID=<id>` with a form body `response=<xml>`, and must
//!   NOT name a target client: with one, the server forwards it like a controller's command and answers 404;
//! * a push is `POST /player/proxy/timeline?commandID=<id>` with a form body `timeline=<xml>`;
//! * `Expect:` is sent empty, or libcurl waits for a `100 Continue` on a body over 1024 bytes.
//!
//! What the commands mean is `app::companion`'s; this module moves bytes.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::client::{pms_headers, Client, QueryBuilder};
use super::servers::{self, ServerId};
use crate::http::StreamEnd;

/// Longer than the server holds a quiet poll, so a quiet one ends by the server's answer.
const POLL_IDLE: Duration = Duration::from_secs(75);
/// The most one poll's answer may carry.
const MAX_POLL_BYTES: usize = 64 * 1024;
/// What this player can do, in the protocol's words. No `navigation` and no `mirror`: neither is answered.
const CAPABILITIES: &str = "timeline,playback,playqueues";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollEnd {
    /// The server answered: a command envelope, or nothing (a quiet poll).
    Answered(Vec<u8>),
    /// It answered with an error status.
    Status(u16),
    Cancelled,
    /// No answer, or this client may not ask now (blank token, no data I/O, a refused origin).
    Failed,
}

/// The server a controller can reach this television through: one this account OWNS, the current server
/// first. A friend's server is never polled, so nobody else's household can start playback here.
pub fn proxy_server() -> Option<ServerId> {
    let eligible = |sid: ServerId| {
        servers::facts(sid).is_some_and(|f| f.owned)
            && servers::client_for(sid)
                .is_some_and(|c| c.has_token() && !c.data_io_disabled() && c.credential_transport_open())
    };
    let current = servers::current();
    if current.is_set() && eligible(current) {
        return Some(current);
    }
    servers::ids().find(|&sid| eligible(sid))
}

impl Client {
    /// The identity controllers address this television by.
    pub fn companion_id(&self) -> &str { &self.client_id }

    /// One long poll, run to its end on the calling worker.
    #[track_caller]
    pub fn companion_poll(&self, _off: &plx_base::task::OffFrame, poll_id: u32, cancel: &AtomicBool) -> PollEnd {
        if self.data_io_disabled() || !self.has_token() {
            return PollEnd::Failed;
        }
        let path = self.with_token(
            &QueryBuilder::new("/player/proxy/poll")
                .int("wait", 1)
                .int("commandID", i64::from(poll_id))
                .str("deviceClass", "tv")
                .int("protocolVersion", 3)
                .str("protocolCapabilities", CAPABILITIES)
                .build(),
        );
        let mut owned = pms_headers(&["Accept: application/xml", "Connection: close"]);
        owned.extend(self.notify_identity_headers());
        let headers: Vec<&str> = owned.iter().map(String::as_str).collect();
        let mut body = Vec::new();
        let mut too_long = false;
        let end = crate::http::stream(
            self.origin(),
            &path,
            &headers,
            self.resolve_pin(),
            POLL_IDLE,
            cancel,
            &mut |chunk| {
                too_long = body.len() + chunk.len() > MAX_POLL_BYTES;
                if !too_long {
                    body.extend_from_slice(chunk);
                }
                !too_long
            },
        );
        match end {
            _ if too_long => PollEnd::Failed,
            StreamEnd::Closed => PollEnd::Answered(body),
            StreamEnd::Status(204) => PollEnd::Answered(Vec::new()),
            StreamEnd::Status(status) => PollEnd::Status(status),
            StreamEnd::Cancelled => PollEnd::Cancelled,
            StreamEnd::Consumer
            | StreamEnd::Idle
            | StreamEnd::Refused
            | StreamEnd::Unsupported
            | StreamEnd::Transport(_) => PollEnd::Failed,
        }
    }

    /// Answer the command the server handed over as `proxy_id`.
    #[track_caller]
    pub fn companion_reply(&self, off: &plx_base::task::OffFrame, proxy_id: &str, xml: &str) -> bool {
        self.companion_post(off, "/player/proxy/response", proxy_id, "response", xml)
    }

    /// Tell the controllers behind the server what is playing now.
    #[track_caller]
    pub fn companion_timeline(&self, off: &plx_base::task::OffFrame, command_id: i64, xml: &str) -> bool {
        self.companion_post(off, "/player/proxy/timeline", &command_id.max(0).to_string(), "timeline", xml)
    }

    #[track_caller]
    fn companion_post(&self, _off: &plx_base::task::OffFrame, path: &str, command_id: &str, field: &str, xml: &str) -> bool {
        if self.data_io_disabled() || !self.has_token() {
            return false;
        }
        let path = self.with_token(&QueryBuilder::new(path).str("commandID", command_id).build());
        let mut owned = pms_headers(&["Content-Type: application/x-www-form-urlencoded", "Expect:"]);
        owned.extend(self.notify_identity_headers());
        let form = format!("{field}={}", super::urlenc_str(xml));
        crate::http::post_form(self.origin(), &path, owned, form.as_bytes(), self.resolve_pin())
            .is_some_and(|status| (200..300).contains(&status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plex::origin::Origin;
    use plx_base::task::OffFrame;
    use plx_base::testnet::{self, CLIENT_WAIT};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn client(port: u16) -> Client {
        Client::new(ServerId::UNSET, "machine", Origin::http("127.0.0.1", i32::from(port)), "tok", "cid-own")
    }

    /// Serve one request with `answer`, and hand back the request as it was read.
    fn serve(answer: &'static str) -> (u16, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = testnet::accept_client(&listener, CLIENT_WAIT);
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).into_owned();
                let done = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let want = head.lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    body.len() >= want
                });
                if done || n == 0 {
                    break;
                }
            }
            s.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        (port, server)
    }

    #[test]
    fn a_poll_names_this_player_and_returns_the_envelope() {
        let _serial = plx_base::testlock::serial();
        let (port, server) = serve("HTTP/1.1 200 OK\r\nContent-Length: 17\r\nConnection: close\r\n\r\n<MediaContainer/>");
        let end = client(port).companion_poll(&OffFrame::for_test(), 7, &AtomicBool::new(false));
        assert_eq!(end, PollEnd::Answered(b"<MediaContainer/>".to_vec()));
        let request = server.join().unwrap();
        assert!(request.starts_with("GET /player/proxy/poll?wait=1&commandID=7&deviceClass=tv&protocolVersion=3"), "{request}");
        assert!(request.contains("X-Plex-Client-Identifier: cid-own"), "{request}");
        assert!(request.contains("X-Plex-Device-Name: "), "{request}");
    }

    #[test]
    fn a_reply_is_a_form_post_that_names_no_target() {
        let _serial = plx_base::testlock::serial();
        assert!(plx_net::net::global_init());
        let (port, server) = serve("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        assert!(client(port).companion_reply(&OffFrame::for_test(), "42", "<a b=\"1&2\"/>"));
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /player/proxy/response?commandID=42&"), "{request}");
        assert!(!request.contains("Target-Client-Identifier"), "the server would forward it as a command: {request}");
        let body = request.split_once("\r\n\r\n").unwrap().1;
        assert_eq!(body, "response=%3Ca%20b%3D%221%262%22%2F%3E");
    }

    #[test]
    fn a_blank_token_asks_nothing() {
        let c = Client::new(ServerId::UNSET, "machine", Origin::http("127.0.0.1", 1), "", "cid-own");
        assert_eq!(c.companion_poll(&OffFrame::for_test(), 0, &AtomicBool::new(false)), PollEnd::Failed);
        assert!(!c.companion_reply(&OffFrame::for_test(), "1", ""));
    }
}
