# Tuning a live channel on Amber from another app

For whoever writes the controller (the Unfolded Circle integration, `uc-intg-plex`). Amber's side of remote
play is in [remote-play.md](remote-play.md).

Status: works against the test server (`tests/mock_pms.py`). Not yet confirmed: that a real Plex Media Server
relays this `key` unchanged. Amber logs the key it receives, so the first real command settles it.

## The command

The same command a film is started with, relayed by the Plex server to the player:

```text
GET /player/playback/playMedia
    ?key=<the channel's address, below>
    &type=video
    &machineIdentifier=<the server's machineIdentifier>
    &offset=0
    &commandID=<n>
X-Plex-Target-Client-Identifier: <Amber's client identifier>
```

| Parameter | |
| --- | --- |
| `key` | Required. `/livetv/dvrs/<dvr key>/channels/<channel id>`, for example `/livetv/dvrs/18/channels/102` |
| `type` | `video`, or left out. Anything else is ignored |
| `machineIdentifier` | Send it. Left out, it means the server that relayed the command |
| `offset` | Ignored: a channel starts live |

Send no `ratingKey`, `containerKey` or play queue. Do not tune the channel first: Amber tunes it, because the
stream has to belong to the playback session that tuned it.

## The channel id

| Step | Request | Take |
| --- | --- | --- |
| 1 | `GET /livetv/dvrs` | the FIRST `Dvr`: its `key` and `epgIdentifier` |
| 2 | `GET /<epgIdentifier>/lineups/dvr/channels` | each `Channel`'s `id` |

- `id` is the identifier. It is also the `channelIdentifier` on the guide's airings. For the list on screen use
  `vcn` (the channel number), `title` and `thumb`.
- `vcn` is not accepted in place of `id`, even where the two look alike: numbers can repeat.
- Only the first DVR's channels: that is the guide Amber shows.
- Percent-encode the id as one path segment, then encode the whole `key` as any query value. An id of `ABC/News`
  makes the key `/livetv/dvrs/18/channels/ABC%2FNews`, which is sent as
  `key=%2Flivetv%2Fdvrs%2F18%2Fchannels%2FABC%252FNews`.
- Amber looks for the id both as it arrives and decoded, so a relay that decodes once too often does no harm.

With python-plexapi, `playMedia()` cannot be used: it makes a play queue from a library item. Send the command
itself, on the same client object a film is sent to. `sendCommand` does the second encoding:

```python
from urllib.parse import quote

key = f"/livetv/dvrs/{dvr_key}/channels/{quote(channel_id, safe='')}"
client.sendCommand("playback/playMedia", key=key, type="video",
                   machineIdentifier=plex.machineIdentifier, offset=0)
```

## What Amber does

| On the television | Result |
| --- | --- |
| Home or any other page | the tuning screen, then the channel |
| A film or episode | it ends (its position is kept), then the channel is tuned |
| Another channel | it plays on under the tuning screen until the new one is ready |
| The same channel | nothing changes; from the guide's small picture it goes full screen |
| Another channel still being tuned | the later request wins |

- **The reply only says the command arrived.** Tuning takes a few seconds and can fail (no free tuner).
- **Tell success by the state.** The timeline says `buffering` from the request until the channel plays, then
  `playing`; `stopped` means it did not start.
- **The timeline does not name a channel.** It has no `key` or `ratingKey` while live TV plays. For the channel and
  the programme read the server's `/status/sessions`, as for any live session.
- **Stop** ends the channel, or gives up a tune in progress. Pause and play work. Seeking is not offered.
- **A channel that is not in the guide**, or on another DVR, is refused and what is playing carries on. If the guide
  has not loaded yet, Amber waits up to 15 seconds for it.
- Amber has to be open on the television, as for films.

## Checking it

Amber's event log (`plxnative-events.log`) has, for each request:

```text
remote: playMedia key=/livetv/dvrs/18/channels/102
remote: TuneChannel { .. }
livetv: tune ok -> session (..)
```

The first line is the key exactly as the server relayed it, up to any `?`, so it never carries a token. If it
appears without a `TuneChannel` line after it, the key did not arrive in the shape above. `deeplink: not tuned (..)`
says why a channel was refused.
