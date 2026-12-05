//! Amber: shuffled play of a show or season. The server shuffles (`POST /playQueues` with `shuffle=1`,
//! `plx_plex::plex::Client::shuffle_queue`) on a worker; the first episode then plays through the page's own
//! play path (`content::content_requests`), and every episode after it follows the shuffled queue.

use std::sync::Mutex;

static START: Mutex<Option<plx_plex::plex::QueueRow>> = Mutex::new(None);

/// Shuffle the episodes of `rk` (a show or a season) on server `sid`, and play the first.
pub(crate) fn start(sid: plx_plex::plex::ServerId, rk: String) {
    let spawned = std::thread::Builder::new().name("shuffle".into()).spawn(move || {
        let Some(client) = plx_plex::plex::client_for(sid) else { return };
        match client.shuffle_queue(&rk) {
            Some(row) => {
                plx_base::eventlog::log(&format!("shuffle: queue ready, first rk={}", row.rk));
                if let Ok(mut s) = START.lock() {
                    *s = Some(row);
                }
            }
            None => plx_base::eventlog::log("shuffle: the server did not shuffle"),
        }
    });
    if spawned.is_err() {
        plx_base::eventlog::log("shuffle: no worker");
    }
}

/// The first episode of a shuffle that is ready to play (taken once).
pub(crate) fn take_start() -> Option<plx_plex::plex::QueueRow> {
    START.lock().ok()?.take()
}
