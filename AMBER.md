# Amber

A fork of [PlxNative](https://github.com/plxnative/plx-native) (GPL-3.0-or-later) that keeps its native
speed and gives it the look and feel of the official Plex app on LG webOS. Not affiliated with Plex or
with PlxNative. Everything upstream documents still applies unless this file says otherwise.

## What is different from upstream

| | upstream | Amber |
|---|---|---|
| app id / name | `com.beb.plxnative` / PlxNative | `com.dgaust.amber` / Amber (installs beside PlxNative) |
| artwork | PLX logo and splash (reserved to upstream) | its own amber chevron mark |
| accent | white material tinted by the page | Plex amber (`theme::ACCENT`, `CONTROL_FOCUS_TOP/BODY`, `CARD_FOCUS_RING`) |
| focused card | scale and glow | scale, glow and an amber outline (`widgets::card_named_led`) |
| navigation | a pill bar across the top | a sidebar down the left edge (`widgets::rail_cell`, `StripRender::draw`) |

The sidebar is the SAME strip as upstream's top bar - same keys, same members, same focus group
(`containers::tabs::STRIP`). Only three things changed: where the members stand (`tab_geometry` puts
them in a column of `RAIL_CELL` squares under the profile chip), how they are drawn (marks in the
gutter at rest; a dark panel with their names while focus is in the bar), and which keys travel it
(the group is a `Column` reached with LEFT; UP still reaches it from the top of a page through the
pages' own links). It no longer lifts off the top when a page scrolls (`screen::chrome_lift` is 0).

## Building

- **The TV package** is built by GitHub Actions: `.github/workflows/amber-build.yml`, on every push to
  `amber` and on demand for any branch (`gh workflow run "Amber build" --ref <branch> -f
  flavor=stable|debug`; use the workflow's name - right after a push the new run's id may not be listed
  yet, so match it by head SHA). The ARM build needs an arm64 Linux or macOS host - the webOS NDK has
  no x86-64 Linux build - so it cannot be built on a Windows PC. The `.ipk` is the run's artifact,
  `amber-<flavor>-ipk` (`gh run download <id>`).
- **The simulator** builds and runs on x86-64 Linux, including WSL: `make sim-linux`
  (about 3 minutes after an edit). It runs headless under `xvfb-run`. It cannot show what needs a
  signed-in account (some Settings rows), Live TV, or the app going to the background.
- **Tests** all pass: `cargo test --lib` (the app crate) and `-p plx_ui -p plx_screens -p plx_data
  -p plx_media --lib`; run `plx_plex` through `make test-crate C=plx_plex` (a bare cargo run of it fails
  its loopback and server-slot tests without the Makefile's environment). Upstream tests that pin a
  design Amber changed on purpose (the top bar, the billboard as a focus stop, captions on focus only,
  item pages without the bar, white focus, the chip inside the 5% safe area) are `#[ignore = "Amber:
  ..."]`d with the reason: 53 in the app crate, 25 in `plx_ui`, 16 in `plx_screens`. Settings
  tests pin the root's row list, row count and scroll distance, so a new Settings row means updating
  `settings_v2_tests.rs` and `settings_draw_and_lifecycle_tests.rs`.
- **On a TV**, the release build has no dev triggers. What the app did is in the event log,
  `/tmp/com.dgaust.amber/plxnative-events.log`: `livetv:`, `music:`, `sonos:` and `player:` lines.
- Upstream's own release, nightly and site workflows are still in the tree and are not used. A weekly
  "Dependency updates" workflow opens pull requests against `amber`.

## Looking at a change without a television

`tools/screenshots.py` renders named scenes from `tests/screenshots/scenes.json` against the mock
server's demo library (no Plex account). Two additions here:

- the website-only outputs were dropped from the scene list (they need a headless browser);
- a scene may press remote keys: `"remote": [[seconds_after_boot, "left"], [4.2, "ok"]]`, written to
  the app's key FIFO, with an `after_ms` later than the last press. The `amber-rail-*` scenes use it.

```sh
xvfb-run -a -s "-screen 0 1920x1080x24" python3 tools/screenshots.py \
  --bin rust-modules/target-sim/release/plxnative-sim --out /tmp/shots --only library,amber-rail-lib
```

`python3 tools/demo_library.py derive` fetches the demo artwork once (needs Pillow and ffmpeg).

## Since the first cut (2026-11-17/18)

- **The sidebar is on every page but the player** - Home, the libraries, Search, Watchlist, Live TV
  and the item pages (movie, show, season, episode, person, collection: `AppArg::Content` wears
  `Chrome::TabBar`). Left from a page's leftmost stop reaches it (item-page groups are reachable
  only vertically, so a sideways search lands on nothing but the sidebar); an item page marks the
  entry it was opened from. Entries can be reordered and hidden (*Edit sidebar*), and Home's rows
  moved and hidden from a card's menu (`data::layout`, saved beside the app's state).
- **The page is shifted right of the sidebar** by `widgets::page_shift`; anything a page places by
  screen width (the A-Z and decade rails, the library header) is laid out in page space, the
  screen's width less `PAGE_SHIFT_CLOSED`.
- **Home's billboard** shows Continue Watching's art only (topped up to five from the rest of the
  catalog, rated M or under, when Continue Watching has fewer than three). It has no buttons or
  pager and is not a focus stop: Home opens on the first row's first card under it.
- **Live TV** (`plex::livetv`, `screens::livetv`, `app::livetv`): the DVR's channels and a guide
  grid (now line, aired part dimmed, details of the focused programme). OK on an airing on now
  tunes it - by the tuner's channel from the DVR's mapping; PMS 1.43.5 refuses the guide's own id
  with 400 - and plays `/livetv/sessions/<uuid>` through the ordinary player path.
- **A clock** top right on every page with the sidebar.
- **Captions under every poster**, title always on, each row keeping the caption's room so nothing
  slides as focus moves (`caption_policy::CAPTIONS_ALWAYS`; off under `test-support`, where the host
  suites grade upstream's focused-band geometry).
- **INFO** (the LG remote's, scancode 499) opens the focused item's actions at once, as a held OK
  does, for remotes that cannot hold.
- **Home's On Now row**: what is airing on each Live TV channel; OK tunes it, INFO offers its row's
  options. **The billboard** follows the focused card and does not turn over by itself.
- **Live playback holds**: a live session reports its timeline (the player had skipped samples with no
  duration, and PMS ended the grab after ~3 minutes) and pings its transcoder every 20 s; every live
  report and ping is in the event log (`livetv:` lines).

## Since the UI review (2026-11-18 to 11-23)

- **Player HUDs**: Settings > Playback > Player HUD offers four more beside the built-in one: **Slim** (one line),
  **Theatre** (title and tools over the bar, Info and Chapters as tabs, no play button), **Storyteller** (the
  synopsis when paused) and **Big Buttons**. They are compiled in (`hud_format::AMBER_CHOICES`, sources in
  `hud_format/fixtures/amber-*`; repack with `PLX_HUD_BUNDLE_WRITE=1`) and use theme inks only. Buttons draw only
  in segments that `up_next.replaces` names.
  Storyteller shares the built-in HUD's chapters strip. The page shows a picture of each, in the theme's colours
  (`player_hud::shipped_pictures`): when a HUD's look changes, render it again and run `tools/hud_pictures.py`.
- **Search** (rebuilt 2026-12-26): choosing Search always starts one - an empty box, the keyboard up
  (`SearchPageCmd::Type`, sent once the page stands on top; raised at mount it came down again in the same frame as
  focus left the sidebar). OK on the keyboard goes to the first result, waiting for it if it has not landed. The old
  results stay until the new ones land. **Top results** (`data::search::top`) comes first: the best matches by NAME
  across every kind, left out when it would only repeat the shelf under it. Up at the top does nothing.
- **RIGHT from the sidebar** returns to the exact card LEFT or BACK left, on Home, the libraries, Search and
  Watchlist as on the item pages (`Bridge::rail_return_key`).
- **Live TV tuning**: BACK on the tuning screen gives the tune up (`livetv::cancel_tune`); the server's late answer
  is dropped and its session released.
- **Player**: Plex-style controls (title, meta line, a thin bar with elapsed/remaining, transport in
  the centre, subtitles / audio / chapters / info / more on the right; `hud_format/fixtures/amber`).
  OK over the picture shows the controls without pausing; focus opens on play/pause; the slider
  moves only after OK grabs it. PLAY on any card plays it (an On Now card tunes it).
- **Settings is a page** beside the sidebar (pushed, not a modal surface; `app::bridge::open_settings_at`,
  `RouteSurface::strip_reachable`); LEFT at its first page reaches the sidebar.
- **Consistency**: dates with a named month (`fmt::pretty_date`); "4m left" everywhere; the movie and
  show pages' meta line in Home's billboard order (kind, year, runtime, genres, badges); the
  Watchlist title on the grey plate and no sort control with nothing to sort; the account menu
  beside the sidebar; the Hold OK hint never frozen under a menu; the clock steps aside while a page
  is scrolled (`widgets::page_scroll`); a full-screen trailer hides the sidebar and clock
  (`Screen::hides_chrome`).
- **Performance**: the Live TV guide rebuilds its snapshot only when the guide, tune or minute moves
  (`livetv::model_stamp`; it held the guide at ~42 Hz); a focused long title glides twice then rests
  (`Marquee::settled`; looping forever held any page at 60 fps); the player's menus dim with one
  plain rect (`overlay::AMBER_FLAT_DIM`; the underlay-field dim held the player at ~40 fps).
- **Live TV**: streams ask for `subtitles=none` (PMS burnt captions in and stalled); the last guide is
  kept on disk (`<app>-livetv.json` beside the layout file) so the sidebar entry and Home's On Now row
  are there from the first frame; a live title follows the guide when the next airing starts
  (`livetv::retitle`).
- **A cast member's page** seats its own focus once the person lands (it fell back to the sidebar).

## Live TV and the DVR (2026-11-24 to 12-06)

All in `plex::livetv` (client calls), `screens::livetv` (the guide page) and `app::livetv` (tuning,
keepalive, the guide snapshot).

- **Re-tune**: a live stream that fails or ends is tuned again.
- **While a channel plays**: CH+/CH- change channel (the old channel is ended first and the tuning
  screen shown); the HUD shows what is on next; its title follows the guide every frame.
- **Start buffering**: a broadcast-tuner channel (by source) holds its start until 10 s are buffered,
  15 s at most, so a pause in the feed does not freeze the picture.
- **DVR**: in the guide, REC (scancode 453, not 416), INFO or a held OK on any programme, and OK on one
  that is on later, opens the **recording page** (nothing is recorded until it is asked for there)
  (`screens::livetv::record`): this episode, the series or the film, with the server's own settings
  (`/media/subscriptions/template`) under the cards and all of them on a page of their own. It is a
  view inside the guide's page, not a page: a channel playing in the guide's box ends when another
  page takes over. A rule is changed with `PUT /media/subscriptions/<id>?prefs[..]=..`, which cannot
  move it to another library. Guide and Recordings are tabs in the library pages' header row;
  Recordings lists what is coming up by day beside the rules.
  A series starts on new and repeats, whatever PMS suggests: only a media's `premiere` flag counts as
  new, and most guides set it on nothing. The page warns when the options leave out all that is coming.
- **Channel order**: a colour key (wcode 486-489 on the Magic Remote) picks the focused channel up,
  Up/Down place it, OK or the key drops it. Kept in the layout file.
- **Home rows**: Movies On Now and Shows On Now from the guide, and Recent Channels as square tiles a
  poster's width (Home counts a row of square tiles at its own pitch).
- **Back from a playing channel** lands on the guide, which keeps the channel playing in a 16:9 **video
  box** under the clock (`screens::livetv::video_box`, the native `vp_box` call in
  `platform/webos/video_sink.rs` / `video_plane.c`; the page clears its own frame through the hole).
  The box is the first focus stop above the grid; OK on it returns to full screen without a re-tune.
  On webOS 5+ (the SM8600, exported window path) leaving the box restores the destination `vp_place`
  last set, so non-16:9 video is not stretched.
- **Over the guide** the sidebar floats at 90% with a feathered right edge (blur was declined). Back
  opens the sidebar first; Back from the sidebar reaches Home.
- **App switch** (`app::livetv::note_away` / `take_away` / `tune_after_away`, wired in `app::run`):
  PMS ends a live transcode about 3 minutes after its keepalive stops, so a channel left playing in the
  background came back black. Going to the background now remembers the channel and whether it was
  full screen, and leaves the player; coming back to the foreground tunes that channel again if it was
  full screen (from the guide box, the guide is simply shown again). The guide's tune handoff
  (`take_ready`) waits for the foreground.

## Home, screensaver and quit (2026-11-24 to 12-04)

- **Screensaver** (`app::screensaver`, `screens::screensaver`, `data::saver`): fanart from films and
  shows rated M and under, with a clock and caption that wait for the picture; the first read waits
  90 s after start-up. Playback, trailers and a live channel in the guide box restart the idle clock.
  While music plays it shows the artist and album, drifting on whole pixels. Settings → Screensaver.
- **Quit prompt** (`screens::quit_prompt`): Back at the top of Home asks *Quit Amber?*; Quit goes to
  the TV's menu. It is a surface presented over Home (`NavOp::Present`, the decision dim, a panel), so
  Home stays drawn under it; as a page it painted the screen black. The screensaver takes the whole
  screen (no sidebar).
- **Home**: Move row picks a row up, Up/Down move it any number of rows, OK puts it down; the
  billboard comes in on arrival by Glide, Fade, Rise (default) or None (Settings → Home animation);
  the page backdrop is requested at 1600x900; staged server updates land after 4 s idle; the viewer's
  row layout is applied on every publish. A press that asks for the page you are on does nothing,
  and Home from the sidebar waits up to 450 ms for a fresh hub load (`playback::hold_tab_to_home`).
- **Navigation review** (2026-12-05): Back opens the sidebar before leaving Home or Search, Back from
  the sidebar selects Home, Left off a library header reaches the sidebar. The review's findings,
  fixes and open recommendations are in `docs/amber-review-2026-12-05.md`.

## Films and TV shows (2026-11-24 to 12-06)

- **Player**: the progress bar is held while it has focus and let go when focus leaves (no OK to
  grab it). Full-screen trailers take the whole screen from the moment they go full screen.
- **Seasons**: posters show the number of unwatched episodes in a circle, upper right, drawn like the
  watched tick; a season opens on its first unwatched episode. An episode on Home opens its show on
  that episode. Libraries show their item count in the header.
- **Up Next countdown**: Settings row, Never / 5 / 10 / 15 / 30 s.
- **Shuffle a show** (`app::shuffle`): a shuffle disc after Play on a show page offers Shuffle Show or
  Shuffle Season.
- **Rewind on resume** (`app::playback::resume_with_rewind`, `rewind_target`): a resume from pause
  starts `resume_rewind_secs` back (Off / 2 / 5 / 10, default 2; `data::layout`, Settings → Playback).
  It applies to the play/pause toggle, OK on the picture and the PLAY key. Live TV plays on, and a
  seek made while paused (`SOUGHT_WHILE_PAUSED`, set in `commit_seek`) plays from that spot.

## Music and Sonos (2026-11-27 to 12-02)

Design and decisions: `docs/music-design.md`. `docs/music-status.md` is a snapshot from 2026-11-27 and
lists as missing several things built since (lyrics, Home's music row, the mini player pill, the music
screensaver).

- **Plex client** `plex::music`; **decoder** `play-feed/src/music_decode.rs` (memory AVIO, the bundled
  FFmpeg with the flac, mp3, ogg, wav, aac and aiff demuxers, 48 kHz stereo PCM); **engine**
  `app::music` (one pipeline Load per listening session, one continuous PCM feed, a black H.264 frame
  so the TV binds its output - `music_black.h264`); **pages** `screens::music`.
- **Playback**: the file streams as it downloads, a little ahead of the decoder; the next track is
  decoded ahead (its first 24 MB held ready); crossfade and loudness levelling; radio from sonic
  similarity; a file shorter than Plex says no longer stalls the end of a track (Plex serves some MP3s
  a few KB short; the 416 loop).
- **Pages**: Recommended, Artists, Albums, Tracks, Playlists, Settings tabs in the library header row;
  an artist page is a grid of album covers with Play/Shuffle on top; grids glide like the library
  pages. Now Playing has the transport and a rating; **lyrics** (Plex `/library/streams/<id>`, timed
  LRC preferred) on the green key or the Lyrics button, with marks on tracks that have them.
- **Everywhere**: a now-playing pill beside the clock; the blue key opens Now Playing (except in the
  Live TV guide, which keeps its colour keys); media keys work on every page but the video player;
  Screen off blacks out the whole screen; Home has a Recently Added Albums row.
- **Sonos** (`app::sonos`): the speaker fetches from Plex and the TV is the remote; group speakers
  with checkboxes and a group volume, read back every 3 s (`watch_volumes`) so other remotes' changes
  show; tracks above 48 kHz are re-encoded by the server; the chosen speaker is remembered and dropped
  on a failed start; a soundbar is put back on its TV input when the music returns to the TV.

## Not done

- **The display stays at 50 Hz after 25/50 fps video** until the next 60 Hz one, so menus run at
  50 fps. The TV's `com.webos.service.tv.display/private/setMediaVideoData` looks like the lever;
  its payload is undocumented and an installed app may not be allowed to call it.
- **On a TV, not yet seen**: rewind on resume, the Live TV app-switch re-tune, shuffled playback, the
  quit prompt over Home, the guide box letterboxing a non-16:9 channel (`run::live_box_fit`, from
  `player::video_viewport`; on the SM8600 also the `vp_place` restore), the sidebar without its seam,
  Back on an item page going to the top first (`DetailScreen::fold_to_top`), a collection opening on
  its header (it opened on the sidebar), and Home no longer republishing when any setting is saved.
- **Review recommendations** (`docs/amber-review-2026-12-05.md` §3): done but for #4, the sidebar
  moving the page as you go (on the back burner, by choice). Music and Settings were not walked for
  Back/Left.
- **Live TV**: *What's On* rows and Plex's free channels.
- **Music**: search, playlist editing, a visualiser, Dolby Digital / DTS passthrough, playing on after
  leaving the app; whether LG delivers the TV's volume keys to an app (for Sonos volume) is unknown.
- **Screens**: the remaining differences from the official app are mapped in
  `docs/amber-screen-map.md`.
- Photos are not in upstream either.
