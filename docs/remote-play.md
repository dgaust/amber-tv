# Remote play

A Plex app on a phone, or Plex in a browser, can start a film or an episode on Amber and steer it:
play, pause, stop, seek, skip back and forward, previous and next. It can also tune a live channel, which
Plex's own apps do not ask for; [remote-live-tv.md](remote-live-tv.md) is how another app does.

## How it works

Nothing on the network connects to the television. Amber keeps one request open to the household's own
Plex server (`GET /player/proxy/poll`), and the server answers it with whatever a controller sent to this
device. Amber answers each command (`POST /player/proxy/response`) and tells the server what is playing
(`POST /player/proxy/timeline`): at once when it changes, every second while it plays. It also tells plex.tv
that it is a player reached through that server (`POST /devices/{id}`), which is what puts it in the list of
players in Plex's apps.

| Part | Where |
| --- | --- |
| The requests to the server | `rust-modules/plex/src/plex/companion.rs`, `account.rs::register_player` |
| The messages, read and written | `rust-modules/src/app/companion/wire.rs` |
| Who is told what, and when | `rust-modules/src/app/companion/machine.rs` |
| The meeting point with the app | `rust-modules/src/app/companion/mod.rs` |
| The two threads | `rust-modules/src/app/adapters/companion.rs` |

A title goes through the same door as a launch link (`docs/launch-links.md`): what is playing ends, Home is
brought up, and the title plays, from the position the controller named, else where Resume would. A
position of 0 counts as none: Plex's phone app sends it for a title left half way. Sign-in,
the profile picker and a menu that is open are never interrupted; the title starts once they are gone. The
other commands are the player's own requests, the ones the remote's keys ask for.

A channel goes through that door too, and is then tuned as the guide tunes it (`app::livetv::tune`). A film is
ended first; a channel is replaced in place.

The wire details come from upstream's work on the same feature (plyn-tv/plyn #1700 and #1703).

## What it does not do

- Amber has to be on screen. In the background the request is dropped.
- Only a server this account owns is asked, so nobody else's household can start something here.
- Music and photos are not started from a phone, and a playlist plays its first title only: Amber builds its
  own queue (the show's next episodes), not the controller's.
- Volume, and changing the audio or subtitle track from the phone, are accepted and ignored.

## Trying it without a television

`tests/mock_pms.py` holds the poll and takes a controller's part:

```text
curl -d '{"path":"/player/playback/playMedia","params":{"key":"/library/metadata/1000"}}' http://127.0.0.1:PORT/_mock/remote
curl http://127.0.0.1:PORT/_mock/remote
```

The event log says `remote: ready for play commands` once the server has answered, and names each command.
