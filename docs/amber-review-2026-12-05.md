# Amber review — code and UX (2026-12-05)

Branch `review`, cut from `music` at `f2505a697` (Live TV guide, the last build installed on both TVs).
Scope: everything Amber adds on top of `origin/amber` (55 files, ~8.5k lines), and a walk of the
app's navigation in the simulator (Home, Search, libraries, Watchlist, Live TV, the player).

Tests at the end of the branch: `plx_screens` 2191 pass; main lib and `plx_ui` at their known
baselines (66 and 25 pre-existing failures, unchanged). `opener_route_tests::a_home_card_is_not_answered…`
fails now and then in a full run and passes alone: it depends on test order, and was not caused by this branch.

## 1. The navigation model (as it now stands)

One rule set for every page that has the sidebar:

| You are… | Back | Left |
|---|---|---|
| Deep in Home (scrolled down) | scrolls back to the top | — |
| At the top of a page (Home, Search, Live TV) | opens the sidebar on that page's entry | from the first column / the first header stop: opens the sidebar |
| In a library or Watchlist grid | goes to the page's header, then the sidebar | the same |
| On the sidebar, on any entry but Home | goes to Home, with **Home** selected and focused | — |
| On the sidebar, on Home | asks "Quit Amber?" | — |
| Live TV, full-screen channel | back to the guide, the channel in its box | — |

Live TV specifics: Up from the guide's first row reaches the video box first (then the tabs); OK on
the box goes back to full screen with no re-tune; OK on the full-screen picture opens the guide only
while the player controls are hidden.

### Fixed on this branch (navigation)

- **Home:** Back at the top used to ask to quit straight away; it now opens the sidebar first. Back
  from the first row no longer "folds" to a billboard that isn't a focus stop.
- **Search:** Back left Search for Home in one press, and the sidebar still showed Search as selected.
  Back now opens the sidebar on Search; a second Back goes to Home with Home selected.
- **Libraries:** Left on the header's first chip was a dead end; it now opens the sidebar, as Left
  from the grid's first column already did.
- **Search / Watchlist → Home:** the sidebar now selects Home when you land there (it kept the old entry).

## 2. Code review — fixed on this branch

| # | Where | Problem | Fix |
|---|---|---|---|
| 1 | `run.rs` `live_guide_key` | OK on a live channel always went to the guide, even with the player controls up and one focused | OK is taken only while the controls are hidden |
| 2 | `screensaver.rs` | A channel playing in the guide's box counted as idle: the screensaver started and then the channel was stopped | a live channel in the guide box counts as watching |
| 3 | `video_plane.c` `vp_box` | Back to full screen on webOS 5+ (SM8600) restored 1920×1080, stretching non-16:9 video | restores the destination `vp_place` last set |
| 4 | `music.rs` `request`/`more`/`request_hubs` | A list still loading when you switched server or profile landed in the new library | results for another server or library are dropped |
| 5 | `music.rs` hubs, `screens/music.rs` | Shelves that failed to load once never came back; after a server switch the page never re-asked for its lists | shelves are retried a minute later; the page asks again after a server, library or status change; failed spawns clear their loading flag |
| 6 | `run.rs` `music_keys` | While music played, the blue key was taken on every page, breaking the guide's colour-key channel move | the Live TV guide keeps its colour keys |
| 7 | `livetv.rs` `retitle` | A title longer than the HUD's buffer was rewritten every frame | compared with what was last written |

## 3. Recommendations (not done)

In order of how much they would help:

1. **Quit prompt over Home.** "Quit Amber?" is drawn as its own opaque page, so the screen goes black
   behind it. It reads as a crash for a moment. It should be a surface (like the item menu) over a dimmed Home.
2. **Video in the guide box keeps its shape.** The box is 16:9; a 4:3 or scope channel is stretched to
   fill it. Fit it inside the box (letterbox), as full screen does.
3. **Sidebar seam.** With the sidebar open there is a faint vertical seam at x≈72: the icon column sits
   over the empty strip the closed sidebar reserves, the rest of the sheet over the page, both at 90%.
   Drawing the page under the column too (or making the column opaque and starting the 90% sheet at
   its edge with a short gradient) would remove it.
4. **Sidebar moves the page as you go** (the official app does; Amber needs OK). This is a bigger
   change and costs a page load per press, so only if it is wanted.
5. **Live TV's Back request.** Leaving the guide sends `LibraryReq::BackToHome { kind: Movie }` and
   relies on a LiveTv exception in `library_command`. Give Live TV its own request.
6. **Long detail pages.** Back pops a detail page at once even when it is scrolled far down; Home
   scrolls to the top first. Consider the same fold for detail pages (low priority).

## 4. Not walked

- **Music** and **Settings** were not walked in the simulator: the mock server has no music library,
  and Settings needs a signed-in account. Their Back and Left behaviour should be checked on a TV
  against the table in §1.
- Live TV on the SM8600 (exported window path): fix #3 needs a check on that set with a non-16:9 channel.
