# Amber

A fast, unofficial [Plex](https://www.plex.tv/) client for LG webOS televisions, with films, TV shows,
music and Live TV in one app.

Amber is a fork of [PlxNative](https://github.com/plxnative/plx-native) by Gleb Linnik. It keeps
PlxNative's native engine: the interface is drawn straight on the GPU, with no browser, no
JavaScript and no web view, and video plays on the TV's own decoder. On top of that it adds the
look and layout of the official Plex app, plus music, Live TV with a DVR, and Sonos playback.

*Amber is an independent project. It is not affiliated with Plex, Inc., LG, or the PlxNative
project.*

## What it adds to PlxNative

### Look and navigation

- **A sidebar down the left edge** replaces the pill bar across the top. Every library has its own
  entry, and you can reorder or hide entries with *Edit sidebar*. The sidebar is on every page
  except the player.
- **Amber focus.** The focused card gets an amber outline as well as the scale and glow.
- **A clock** in the top right of every page.
- **Captions under every poster**, always on, with room kept for them so the rows don't jump as
  focus moves.
- **Back behaves consistently.** Back opens the sidebar before it leaves a page, and Back from the
  sidebar selects Home. Back at the top of Home asks *Quit Amber?*.
- **INFO** on the LG remote opens the focused item's actions, the same as holding OK.
- **PLAY** on any card plays it straight away.

### Home

- **A pictures-only billboard** at the top shows the artwork of what you're partway through, and
  follows the focused card. In Settings → **Home animation** you can choose how it comes in: Glide,
  Fade, Rise (the default) or None.
- **Move and hide rows.** From a card's menu, *Move row* picks a row up, Up and Down move it, and OK
  puts it down.
- **Live TV rows**: On Now, Movies On Now, Shows On Now and Recent Channels.
- **Recently Added Albums** from your music libraries.
- **Opening an episode** opens its show on that episode.

### Films and TV shows

- **The player** has Plex-style controls: the title and details, a thin progress bar with time
  elapsed and remaining, and the transport controls in the middle. Subtitles, audio, chapters and
  info are on the right. OK over the picture shows the controls without pausing.
- **Rewind on resume.** When a paused show or film plays again, it starts a moment back so you pick
  up the thread. Choose Off, 2, 5 or 10 seconds in Settings → Playback → **Rewind on resume**. The
  default is 2 seconds. Live TV isn't affected, and if you skipped while paused it plays from where
  you skipped to.
- **Shuffle a show.** A shuffle button after Play on a show page offers *Shuffle Show* or
  *Shuffle Season*.
- **Season posters** show a count of unwatched episodes, and a season opens on its first unwatched
  episode.
- **Library headers** show the number of items, for example "27 films".
- **Up Next countdown**: Never, 5, 10, 15 or 30 seconds, set in Settings.

### Live TV and DVR

These need a Plex server with a tuner and a DVR set up.

- **A channel guide** with a now line, a dimmed part for what has already aired, and details of the
  focused programme. OK on something airing now tunes it.
- **While a channel is playing**, CH+ and CH− change channel, and the controls show what's on next.
  Back returns to the guide, where the channel keeps playing in a box under the clock. Select the
  box and press OK to go back to full screen.
- **Record from the guide.** REC records the focused episode. Press it again to record the whole
  series, and a third time to cancel. There's also a **Recordings** tab.
- **Reorder channels.** A colour key picks up the focused channel, Up and Down move it, and OK puts
  it down. The order is saved.
- **Reliable playback.** A broadcast channel buffers before it starts, so a pause in the feed
  doesn't freeze the picture. A stream that fails or ends is tuned again. If you switch to another
  app and come back, the channel you were watching starts again instead of leaving a black screen.
- **The last guide is saved**, so the Live TV entry and Home's On Now rows are there as soon as the
  app opens.

### Music

- **Browse** artists, albums and playlists. An artist's page is a grid of their album covers.
- **Now Playing** has the transport controls, a star rating, the queue and **lyrics**: timed lyrics
  where Plex has them, plain text otherwise. The green key opens lyrics, and a mark shows which
  tracks have them.
- **Radio** from Plex's sonic similarity.
- **Crossfade and loudness levelling** in the music settings.
- **Gapless playback.** The next track is decoded ahead of time, so a skip starts at once. Supported
  formats are FLAC, MP3, Ogg, WAV, AAC and AIFF.
- **Keep listening anywhere in the app.** A now-playing pill sits beside the clock, and the blue key
  opens Now Playing from any page.
- **Screen off** blacks out the whole screen while music keeps playing.
- **The screensaver** shows the artist and album while music plays.

### Sonos

- **Play music on Sonos speakers.** The speaker fetches the music from Plex itself, and the TV acts
  as the remote.
- **Group speakers** with checkboxes and set a group volume. The volume follows changes made from
  other remotes.
- **High-resolution tracks** above 48 kHz are converted by the Plex server so the speaker can play
  them.
- **The chosen speaker is remembered.** When the music returns to the TV, a soundbar goes back to
  the TV's input.

### Screensaver

- **Fanart from your films and TV shows** rated M or under, with the time and a caption. Turn it on
  or off in Settings → **Screensaver**.

## Will it work on my television?

Amber is used daily on two 2019 LG sets: an OLED B9 and a NanoCell SM8600. It has the same
requirements as PlxNative, which needs **webOS 4.0 or newer**. PlxNative's
[compatibility list](docs/compatibility.md) and [troubleshooting guide](docs/troubleshooting.md)
apply to Amber too.

Amber has its own app ID, `com.dgaust.amber`, so it installs **beside** PlxNative rather than
replacing it. Each app keeps its own sign-in and settings.

## Installing

Amber isn't in the LG Content Store or the Homebrew Channel catalogue. You install the `.ipk`
package yourself.

1. **Get the package.** GitHub Actions builds it on every push to `amber`, the default branch. Open
   the latest successful
   [Amber build](https://github.com/dgaust/amber-tv/actions/workflows/amber-build.yml) run and
   download its `amber-stable-ipk` artifact.
2. **Put the TV in Developer Mode, or root it.** PlxNative's
   [installation guide](docs/install-and-verify.md) covers Developer Mode and webOS Dev Manager step
   by step. No root is needed. Developer Mode lasts a limited time and must be renewed, or LG removes
   the apps installed through it; a rooted TV with Homebrew Channel doesn't expire.
3. **Install the `.ipk`** with webOS Dev Manager, or from a command line with
   `ares-install --device <tv> amber.ipk`.

## What it doesn't do

- **No photos.**
- **Music has no search and no playlist editing.** Music stops when you leave the app.
- **No typing in server addresses.** Servers come from your Plex account.
- **The display stays at 50 Hz after 25 or 50 fps video** until the next 60 Hz video, so menus run
  at 50 fps until then.
- **It's built for one household's TVs and habits.** Expect bugs on other sets and libraries.

## Privacy

Amber talks to your Plex servers, to `plex.tv` to sign in, to `discover.provider.plex.tv` for cast
biographies, the Watchlist and Continue Watching artwork, and to Sonos speakers on your home
network if you choose one. Crash reports and usage analytics are off unless you turn them on.
[`PRIVACY.md`](PRIVACY.md) has the full statement.

## Building

[`AMBER.md`](AMBER.md) explains how Amber differs from PlxNative in the code, how the package is
built, and how to preview a change without a TV. In short:

- **The TV package** is built by GitHub Actions (`.github/workflows/amber-build.yml`). Run it by
  hand with `gh workflow run "Amber build" --ref <branch>`. The ARM build needs an arm64 Linux or
  macOS host, so it can't be built on a Windows PC.
- **The desktop simulator** builds and runs on x86-64 Linux, including WSL, with `make sim-linux`.
- **The tests** run with `cargo test` in `rust-modules/`.
  [`docs/building.md`](docs/building.md) is PlxNative's build and test guide.

Design notes are in [`docs/music-design.md`](docs/music-design.md) and
[`docs/amber-screen-map.md`](docs/amber-screen-map.md).

## Credits

Amber exists because of [PlxNative](https://github.com/plxnative/plx-native) and its
contributors, who wrote the engine, the player, the Plex client and almost everything under the
features above. If you'd like the original look, or a build that's tested on many more TVs, use
PlxNative.

## Licence

[GPL-3.0-or-later](LICENSE), the same as PlxNative. PlxNative is © 2026 Gleb Linnik, and Amber's
changes are under the same licence. The PlxNative name and brand artwork are reserved to that
project and aren't used by Amber; see [`TRADEMARKS.md`](TRADEMARKS.md). Third-party components and
their licences are in [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md) and `licenses/`. These
notices also ship inside the `.ipk`, including those for the app's own LGPL build of FFmpeg.

Amber is an unofficial client. It isn't affiliated with, endorsed by or sponsored by Plex GmbH, LG
Electronics or Sonos. "Plex", "LG", "webOS" and "Sonos" are trademarks of their respective owners.
