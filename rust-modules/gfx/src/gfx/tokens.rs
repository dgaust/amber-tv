//! The design tokens the renderer itself draws with: the 8-bit colour constructor and the two palette
//! stops `gfx` paints with, the card shading constants its image shader mirrors, and the type-size
//! ladder `text` warms its faces from.
//!
//! They lived in `ui/theme.rs` and moved here (module-layers step L5) because `gfx` and `text` read
//! them and the `gfx` layer may not name `ui`. `ui::theme` imports `rgb8` and the two stops for its
//! private palette and re-exports everything else (`theme::CLEAR_RGB`, `theme::size::BODY`,
//! `theme::with_a`, `theme::CARD_GLOW_A`, …), so every screen still names the token in the place
//! `ui/CLAUDE.md` tells it to look: `theme.rs` stays the one palette, and a token's VALUE is written
//! down once, here.
//!
//! `tools/font-hint-audit.py` parses `pub mod size` out of THIS file.
// The same blanket `ui/theme.rs` carries: a token is added with its role and some rungs/constants
// are read only through the `ui::theme` re-export (or only by a test), which is not dead code.
#![allow(dead_code)]

/// An 8-bit sRGB code as an opaque token value. `rgb8(0x2c, 0x2c, 0x2e)` is `#2c2c2e`.
///
/// Every palette stop is an EXACT 8-bit code, which is load-bearing rather than tidy: the panel is
/// plain 888 with no sRGB framebuffer anywhere in the tree, so a token value IS an sRGB code — and a
/// FRACTIONAL one hands `GL_DITHER` (on by default in GLES2) a half-code to alternate on across a
/// large flat fill, which banded the app ground visibly before it was snapped. So write the code and
/// let this do the division; never a decimal guess.
pub const fn rgb8(r: u8, g: u8, b: u8) -> [f32; 4] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
}

// Neutral — achromatic. These two stops are the ones the renderer paints with directly; the rest of
// the palette is `ui::theme`'s private primitive layer, which imports these so a code is still
// written down in exactly one place.
/// The app ground, Apple TV's shelf gray `#2c2c2e` (`theme::SURFACE_APP`'s stop).
pub const NEUTRAL_500: [f32; 4] = rgb8(0x2c, 0x2c, 0x2e);
/// The scrim ink, near-black `#050508` (`theme::scrim`'s stop). It is NOT merged into `NEUTRAL_950`
/// (`#08080a`, two perceptual units lighter): the hero-text legibility floor
/// (`widgets::hero_scrim_tests::the_hero_text_reads_over_bright_artwork`) has 0.02:1 of headroom and the
/// lighter ink measured 2.48:1 against its 2.5:1.
pub const NEUTRAL_1000: [f32; 4] = rgb8(0x05, 0x05, 0x08);

/// GL clear color — 3-float (`frame_clear` takes r,g,b, no alpha). The app's DEFAULT base, and
/// `theme::SURFACE_APP` itself rather than a second copy of its code (both are [`NEUTRAL_500`]):
/// browsing screens clear to the Apple-TV gray, which is what makes a route change read as a
/// seamless dip. Home overdraws it with `SURFACE_APP` (the identical gray). Two punches through to
/// the hardware video plane use transparent black instead: the player route, and the detail page
/// while a trailer preview has presented a frame (`gfx::frame_clear_through`).
pub const CLEAR_RGB: (f32, f32, f32) = (NEUTRAL_500[0], NEUTRAL_500[1], NEUTRAL_500[2]);

/// Hero/scroll scrim ink; use via `theme::scrim`.

// ── THEMES — the colour sets the viewer can choose (Settings > Theme) ────────────────────────────
// A theme re-inks the app's OWN surfaces and inks: the ground, the panels, the text ladder and the
// focus colour. Everything derived from artwork (the ambient wash, keyed idle faces) and every
// semantic colour (ratings, red/green verdicts, captions) stays as it is: a theme is the app's
// paint, not the picture's. `ui::theme`'s roles read their stop from [`palette`] at draw time, so a
// change shows on the next frame. Graphite (index 0) is the original palette, code for code.

/// One theme's stops. The names say where each lands in Graphite, so a role keeps its job across
/// themes: `ground` is the shelf (`NEUTRAL_500`), `panel`/`panel_low` the sheet gradient
/// (`NEUTRAL_650`/`NEUTRAL_750`), `deep` the near-black sidebar sheet (`NEUTRAL_950`), `text_*` the
/// ink ladder (`COOL_*`), `accent`/`accent_ink` the focus fill and what is written on it, `ring` the
/// focused card's outline and `current` the sidebar's here-you-are mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub name: &'static str,
    pub ground: [f32; 4],
    pub panel: [f32; 4],
    pub panel_low: [f32; 4],
    pub deep: [f32; 4],
    pub text_0: [f32; 4],
    pub text_50: [f32; 4],
    pub text_200: [f32; 4],
    pub text_300: [f32; 4],
    pub text_400: [f32; 4],
    pub accent: [f32; 4],
    pub accent_ink: [f32; 4],
    pub ring: [f32; 4],
    pub current: [f32; 4],
}

/// The themes, in the order Settings steps through them. Index 0 is the default.
pub const PALETTES: [Palette; 6] = [
    Palette {
        name: "Graphite",
        ground: NEUTRAL_500,
        panel: rgb8(0x22, 0x22, 0x24),
        panel_low: rgb8(0x1b, 0x1b, 0x1d),
        deep: rgb8(0x08, 0x08, 0x0a),
        text_0: rgb8(0xf7, 0xfa, 0xfc),
        text_50: rgb8(0xeb, 0xf0, 0xf7),
        text_200: rgb8(0xcd, 0xd3, 0xdd),
        text_300: rgb8(0xb8, 0xbf, 0xcc),
        text_400: rgb8(0x94, 0x99, 0xa3),
        accent: rgb8(0xf7, 0xfa, 0xfc),
        accent_ink: rgb8(0x08, 0x08, 0x0a),
        ring: rgb8(0xff, 0xff, 0xff),
        current: rgb8(0xe5, 0xa0, 0x0d),
    },
    Palette {
        name: "OLED black",
        ground: rgb8(0x00, 0x00, 0x00),
        panel: rgb8(0x11, 0x11, 0x13),
        panel_low: rgb8(0x0b, 0x0b, 0x0d),
        deep: rgb8(0x00, 0x00, 0x00),
        text_0: rgb8(0xf7, 0xfa, 0xfc),
        text_50: rgb8(0xeb, 0xf0, 0xf7),
        text_200: rgb8(0xcd, 0xd3, 0xdd),
        text_300: rgb8(0xb8, 0xbf, 0xcc),
        text_400: rgb8(0x94, 0x99, 0xa3),
        accent: rgb8(0xf7, 0xfa, 0xfc),
        accent_ink: rgb8(0x00, 0x00, 0x00),
        ring: rgb8(0xff, 0xff, 0xff),
        current: rgb8(0xe5, 0xa0, 0x0d),
    },
    Palette {
        name: "Amber",
        ground: rgb8(0x2a, 0x25, 0x20),
        panel: rgb8(0x21, 0x1d, 0x19),
        panel_low: rgb8(0x1a, 0x17, 0x14),
        deep: rgb8(0x0a, 0x08, 0x06),
        text_0: rgb8(0xf6, 0xef, 0xe4),
        text_50: rgb8(0xef, 0xe6, 0xd8),
        text_200: rgb8(0xd9, 0xce, 0xbd),
        text_300: rgb8(0xc9, 0xbc, 0xa9),
        text_400: rgb8(0x9c, 0x92, 0x83),
        accent: rgb8(0xfa, 0xb8, 0x2e),
        accent_ink: rgb8(0x1a, 0x12, 0x04),
        ring: rgb8(0xfa, 0xb8, 0x2e),
        current: rgb8(0xfa, 0xb8, 0x2e),
    },
    Palette {
        name: "Midnight",
        ground: rgb8(0x16, 0x1c, 0x2a),
        panel: rgb8(0x11, 0x17, 0x25),
        panel_low: rgb8(0x0e, 0x13, 0x20),
        deep: rgb8(0x07, 0x0a, 0x12),
        text_0: rgb8(0xee, 0xf3, 0xfb),
        text_50: rgb8(0xe2, 0xe9, 0xf5),
        text_200: rgb8(0xc6, 0xd0, 0xe2),
        text_300: rgb8(0xae, 0xb9, 0xcf),
        text_400: rgb8(0x8a, 0x95, 0xab),
        accent: rgb8(0xa9, 0xc8, 0xff),
        accent_ink: rgb8(0x0b, 0x15, 0x30),
        ring: rgb8(0xa9, 0xc8, 0xff),
        current: rgb8(0xa9, 0xc8, 0xff),
    },
    Palette {
        name: "Forest",
        ground: rgb8(0x1c, 0x26, 0x22),
        panel: rgb8(0x15, 0x1d, 0x19),
        panel_low: rgb8(0x11, 0x18, 0x14),
        deep: rgb8(0x05, 0x0a, 0x07),
        text_0: rgb8(0xee, 0xf6, 0xf1),
        text_50: rgb8(0xe2, 0xee, 0xe6),
        text_200: rgb8(0xc7, 0xd8, 0xcd),
        text_300: rgb8(0xaf, 0xc4, 0xb8),
        text_400: rgb8(0x8b, 0xa1, 0x94),
        accent: rgb8(0x9f, 0xdc, 0xb6),
        accent_ink: rgb8(0x0b, 0x24, 0x18),
        ring: rgb8(0x9f, 0xdc, 0xb6),
        current: rgb8(0x9f, 0xdc, 0xb6),
    },
    Palette {
        name: "Plum",
        ground: rgb8(0x26, 0x1e, 0x2b),
        panel: rgb8(0x1e, 0x18, 0x23),
        panel_low: rgb8(0x18, 0x13, 0x1c),
        deep: rgb8(0x09, 0x06, 0x0b),
        text_0: rgb8(0xf6, 0xf0, 0xfa),
        text_50: rgb8(0xec, 0xe3, 0xf2),
        text_200: rgb8(0xd6, 0xc9, 0xdf),
        text_300: rgb8(0xc6, 0xb6, 0xd0),
        text_400: rgb8(0x9d, 0x8f, 0xa7),
        accent: rgb8(0xe3, 0xc2, 0xf2),
        accent_ink: rgb8(0x2a, 0x0f, 0x38),
        ring: rgb8(0xe3, 0xc2, 0xf2),
        current: rgb8(0xe3, 0xc2, 0xf2),
    },
];

static THEME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The theme in force. One relaxed atomic load and an index: cheap enough for every draw call.
#[inline]
pub fn palette() -> &'static Palette {
    &PALETTES[usize::from(THEME.load(std::sync::atomic::Ordering::Relaxed)).min(PALETTES.len() - 1)]
}

/// Which theme is in force (an index into [`PALETTES`]).
pub fn theme() -> u8 {
    THEME.load(std::sync::atomic::Ordering::Relaxed)
}

/// Put a theme in force; out of range is the default. It shows from the next frame.
pub fn set_theme(i: u8) {
    let i = if usize::from(i) < PALETTES.len() { i } else { 0 };
    THEME.store(i, std::sync::atomic::Ordering::Relaxed);
}

/// The GL clear colour of the theme in force: its ground (Graphite's is [`CLEAR_RGB`]).
#[inline]
pub fn clear_rgb() -> (f32, f32, f32) {
    let g = palette().ground;
    (g[0], g[1], g[2])
}
pub const SCRIM_INK: [f32; 3] = [NEUTRAL_1000[0], NEUTRAL_1000[1], NEUTRAL_1000[2]];

/// Splat a token's rgb with an overridden alpha (e.g. the `env.sp`-baked hub title). Also how a role
/// spells a stop on the white/black **alpha ramps**: `with_a(WHITE, 0.20)`.
pub const fn with_a(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

// ── THE FOCUSED TILE'S LIT-GLASS EDGE (ArtTile component, Claude Design) ────────────────────────
// A FOCUSED art tile only — fades in with the focus pop `f` (0 at rest, 1 fully focused), folded
// into the same `fs_img.frag` pass as the resting sheen above rather than a second draw. Three
// layers, white light only, never a coloured ring or an outset border. The shader carries the
// pixel geometry as literals (it cannot read a Rust `const`); the numbers below are that shader's
// documentation copy, and `gfx.rs`'s `image_focus_geometry_matches_the_shader_literals` test pins
// the two together so one cannot drift from the other.
/// RIM inner glow (`--card-glass-rim-focus`), base layer: `inset 0 0 12px 0 white/.08`, carried
/// inward from the whole perimeter over this many px.
pub const CARD_GLOW_A: f32 = 0.08;
pub const CARD_GLOW_BAND_PX: f32 = 12.0;
/// RIM inner glow, TOP layer: `inset 0 4px 8px -4px white/.12` — a brighter, tighter band hugging
/// the top edge only (one light, from above — the same direction every card shadow falls in).
pub const CARD_GLOW_TOP_A: f32 = 0.12;
pub const CARD_GLOW_TOP_PX: f32 = 6.0;
/// RIM inner glow, BOTTOM layer: `inset 0 -4px 8px -5px white/.06` — fainter, tighter, on the
/// bottom edge (the light's own falloff reaching the far side of the tile).
pub const CARD_GLOW_BOT_A: f32 = 0.06;
pub const CARD_GLOW_BOT_PX: f32 = 4.0;
/// GLARE (`--card-glass-glare-focus`): the top tab bar's own glass crown. The resting 1px
/// perimeter sheen (`theme::CARD_SHEEN`, .22) is lifted to [`CARD_GLARE_A`] for the top `CARD_GLARE_PX`
/// of the tile height, easing linearly back to the plain sheen by `CARD_GLARE_EASE` of the height —
/// `linear-gradient(180deg, card_glare_a 0, card_glare_a 12px, transparent 16%)` masked to the 1px
/// ring. `CARD_GLARE_EASE` keeps the glare on the crown only, rather than running down the sides.
pub const CARD_GLARE_PX: f32 = 12.0;
pub const CARD_GLARE_EASE: f32 = 0.16;
/// The crown's own target alpha — brighter than `theme::GLASS_RIM_LIGHT` (.28) because a 1px hairline
/// over bright artwork needs more contrast than the same hairline over the dark glass track that
/// `theme::GLASS_RIM_LIGHT` was tuned for.
pub const CARD_GLARE_A: f32 = 0.45;
/// GLOSS (`--card-glass-gloss-focus`): `linear-gradient(160deg, white/.14 0%, transparent 34%)`
/// over the artwork — a soft top-left sheen on the face, composited under the RIM/GLARE above it.
pub const CARD_GLOSS_A: f32 = 0.14;
pub const CARD_GLOSS_FADE: f32 = 0.34;
/// The 160deg CSS gradient direction as a unit vector in card-local (x-right, y-down) space:
/// `(sin 160°, -cos 160°)` — mostly down, slightly left-to-right. `sin160 = sin20`, `-cos160 = cos20`.
pub const CARD_GLOSS_DIR: [f32; 2] = [0.342_020_14, 0.939_692_6];

// ── Type scale ───────────────────────────────────────────────────────────────
/// The one legibility-tuned ladder of text sizes for the whole UI — the *size* axis of the design
/// system (colours above, focus geometry below). Authored for a 1920×1080 panel viewed from a
/// couch, so [`size::CAPTION`] (24) is a **hard floor**: nothing in the product chrome renders
/// smaller, because sub-24 text is unreadable at that distance (the old raw 17/18/19/20/21 sizes
/// were exactly what read badly). Pass these to `Painter::text` / `Label` / `TextView` /
/// `text::elide` in place of a raw integer — a size is a *role*, not a magic number (mirrors the
/// "never a raw colour literal" rule). Rungs step ~1.15–1.25×; a role picks the nearest rung.
///
/// Two deliberate carve-outs sit outside the ladder (documented at their call site, not raw
/// literals): the player-HUD now-playing **display title** (larger than [`size::TITLE`]) and the
/// client-rendered **subtitle** caption — both media chrome with their own legibility contract, and
/// both already well above the floor. The boot splash (`anim.rs`) is likewise its own one-off.
///
/// **Rasterization contract:** the render path keeps every rung's stroke weights design-true
/// (light hinting in `text.rs::font_at`, pixel-snapped 1:1 quads via `gfx::snap`), so rung values
/// are chosen for hierarchy and legibility ONLY — no rung needs to dodge px sizes that hint badly.
/// After swapping fonts or touching hinting, re-verify with `tools/font-hint-audit.py`.
///
/// **A size cannot be animated — CROSSFADE two rungs instead.** Glyphs are cached per (size, bold)
/// as rasterized textures, so tweening a point size would rasterize a fresh run every frame and
/// churn that cache. A title that has to change size does it as two `Label` draws whose alphas run
/// opposite on one 0..1 progress: `detail.rs`'s hero → compact title (HERO → TITLE, on the scroll)
/// is how that is spelled. **`person.rs`'s band condense was the second worked example and is
/// gone** — that band stopped condensing (its module doc says why), so its name is one run at
/// `size::DISPLAY` now and a reader sent there for the pattern would conclude the rule is
/// unimplemented.
pub mod size {
    use std::os::raw::c_int;
    /// Full-bleed hero title — the home + detail hero headline.
    pub const HERO: c_int = 72;
    /// Full-card display title — the post-play (Up Next) card's episode name
    /// (`Plex Pass Awareness.dc.html` deliverable D): a one-line headline for a card that owns
    /// the FRAME but not the page, one ~1.2× ladder step past [`TITLE`] without [`HERO`]'s
    /// billboard weight (a 72px line over live credits would read as a new screen, not a prompt).
    pub const DISPLAY: c_int = 48;
    /// Screen / panel title — the in-player Info card title, the scrolled compact title, About column heads.
    pub const TITLE: c_int = 40;
    /// Section headers ("Related", "Cast & Crew") + list-row titles.
    pub const HEADLINE: c_int = 32;
    /// Default reading text (synopsis, hero meta, About paragraphs, empty states) + control labels (Play / action buttons, tabs, pills — one rung under a header).
    pub const BODY: c_int = 28;
    /// Secondary labels — card / episode / chapter titles, cast names, list detail, meta chips.
    pub const LABEL: c_int = 26;
    /// Couch legibility **FLOOR** for ordinary product text — kickers, timecodes, cast roles,
    /// badges and field labels. The deliberately opened diagnostics instrument is the sole
    /// exception; it has its own dense [`DIAGNOSTIC`] rung rather than weakening this product rule.
    pub const CAPTION: c_int = 24;
    /// Fine print — deliberately below the couch floor (explicit design direction, 2026-07-12,
    /// re-tuned on-device 16 → 20 → 22: "bigger, but smaller than the meta line"). De-emphasis is
    /// the point — atmosphere copy beside an outsized title, not content someone must read; labels
    /// the eye needs to catch (the SxEy kicker, meta lines) stay on the regular rungs.
    ///
    /// **NEITHER HERO'S SYNOPSIS IS ON THIS RUNG ANY MORE**, and this doc went on saying "the small
    /// info/synopsis text under the home/detail hero's title block" for both of the releases in
    /// which that was false of one of them and then of neither. Detail's blurb moved to `LABEL`/36
    /// in `aa598bf2`, home's followed when the two were made one block
    /// (`ui::hero_synopsis`, which holds the argument): a hero blurb is the longest run of
    /// prose on its page, so it is READING copy and the recorded "smaller than the meta line"
    /// directive is satisfied at `LABEL` 26 under a `BODY` 28 meta line. What is left here is the
    /// episode row's air date, the rating-row provider captions, the Library's note line, the
    /// player HUD's key capsule and the Source chip's handle — one-line labels, every one of them.
    pub const MICRO: c_int = 22;
    /// Dense engineering read-outs whose primary job is comparing many bounded numeric fields in
    /// one photograph.  This is deliberately below [`MICRO`]: diagnostics are opened on purpose
    /// and read as an instrument, not as ordinary couch copy.  It must never migrate into product
    /// chrome or prose; `app::diagnostics` is its sole owner.
    pub const DIAGNOSTIC: c_int = 20;
}

// ---- the popover menu's glass rim (DS6) ---------------------------------------------------------
//
// `GlassRim::Menu` — a popover's panel. The same shader and the same rounded-rect SDF the standing
// container uses; only the numbers differ, and they live here beside the other renderer-side
// tokens so `gfx.rs` names them rather than restating them. A menu draws them on frozen ground
// (`draw_glass_frozen`): the host snapshot is its sharp source, so it takes no grab.

/// The menu's chamfer, in authored px — the standing container's own 12, for the same reason: a
/// shallow ramp keeps the rim a band at the edge and leaves a menu's rows untouched.
pub const MENU_BEVEL: f32 = 12.0;
/// The menu's peak rim displacement, in authored px — twice the ramp, as the standing container's,
/// so the compression lands ON the rim.
pub const MENU_LENS: f32 = 24.0;
/// How much of the rim shows the captured host page UNBLURRED (`u_sharpw` in `fs_glass.frag`),
/// sampled through the displacement the body's source already takes. 0.4 is the middle rung of the
/// 0.85 / 0.4 / 0 ladder the standing container was laddered over: 0.85 draws a hard sliver of
/// unblurred page at the edge, 0 leaves the lens nothing to bend. UNVERIFIED on the television —
/// the TV feel check for the menu glass picks the final rung.
pub const MENU_SHARP: f32 = 0.4;
/// How much of the panel face's gradient the chamfer sheds at the very rim, so the refracted band
/// is not painted out by a .78-.86 face. Same share as the standing container's.
pub const MENU_RIMCLEAR: f32 = 0.6;

#[cfg(test)]
mod theme_tests {
    use super::*;

    fn lum(c: [f32; 4]) -> f32 {
        let l = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * l(c[0]) + 0.7152 * l(c[1]) + 0.0722 * l(c[2])
    }
    fn contrast(a: [f32; 4], b: [f32; 4]) -> f32 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Graphite is the palette the app was designed in, stop for stop: choosing it changes nothing.
    #[test]
    fn graphite_is_the_original_palette() {
        let g = &PALETTES[0];
        assert_eq!(g.name, "Graphite");
        assert_eq!(g.ground, NEUTRAL_500);
        assert_eq!(clear_rgb(), CLEAR_RGB);
    }

    /// Every theme keeps the floors the original palette meets: body text at 7:1 on the ground and on
    /// the panels, the dimmest text rung at 4:1, and the label on a focused control at 7:1.
    #[test]
    fn every_theme_stays_legible() {
        for p in &PALETTES {
            for (what, bg) in [("ground", p.ground), ("panel", p.panel), ("panel_low", p.panel_low)] {
                assert!(contrast(p.text_0, bg) >= 7.0, "{}: text on {what} {:.2}", p.name, contrast(p.text_0, bg));
                assert!(contrast(p.text_300, bg) >= 7.0, "{}: secondary on {what} {:.2}", p.name, contrast(p.text_300, bg));
                assert!(contrast(p.text_400, bg) >= 4.0, "{}: tertiary on {what} {:.2}", p.name, contrast(p.text_400, bg));
            }
            assert!(contrast(p.accent_ink, p.accent) >= 7.0, "{}: focus label {:.2}", p.name, contrast(p.accent_ink, p.accent));
            assert!(contrast(p.ring, p.ground) >= 3.0, "{}: focus ring {:.2}", p.name, contrast(p.ring, p.ground));
        }
    }

    #[test]
    fn an_unknown_theme_is_graphite() {
        set_theme(200);
        assert_eq!(theme(), 0);
        assert_eq!(palette().name, "Graphite");
    }
}
