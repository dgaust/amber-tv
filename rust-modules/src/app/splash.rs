//! **The app's own splash**, drawn over the first frames while the start-up hold waits for Home (`startup.rs`).
//!
//! The television shows `pkg/splash.png` (the logo on the app's dark ground) until the app presents its first frame. The app
//! now presents at once and draws that same picture over everything, so the hand-over is invisible, and adds three pulsing
//! dots under the logo so the wait reads as work in progress. When Home is ready the picture fades away over Home.

use plx_ui::{Painter, Rect};

/// The dots' ground-relative place: under the logo (centred on the panel, 1080 px tall), centred on the panel.
const DOTS_Y: f32 = 730.0;
const DOT_D: f32 = 14.0;
const DOT_GAP: f32 = 34.0;
/// One pulse, in ms; each dot trails the one before it by a third.
const PULSE_MS: u64 = 1_200;
/// The splash art's own ground, rgb(24, 24, 24).
const GROUND: [f32; 4] = [24.0 / 255.0, 24.0 / 255.0, 24.0 / 255.0, 1.0];
/// Where the logo crop sits on the 1920x1080 panel: `(x, y, w, h)`, as in `pkg/splash.png`.
const MARK: (f32, f32, f32, f32) = (900.0, 440.0, 148.0, 200.0);

/// A dot's `(alpha, scale)` at `ms`: a soft pulse, `index` places behind the first. Pure, so it is tested.
pub(crate) fn dot(index: usize, ms: u64) -> (f32, f32) {
    let phase = ((ms % PULSE_MS) as f32 / PULSE_MS as f32 + 1.0 - index as f32 / 3.0).fract();
    // 0 -> 1 -> 0 over one pulse, eased
    let wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
    (0.25 + 0.75 * wave, 0.7 + 0.3 * wave)
}

#[derive(Default)]
pub(crate) struct Splash {
    /// The picture's GL texture (0: not loaded yet, or unreadable).
    tex: u32,
    tried: bool,
}

impl Splash {
    pub(crate) const fn new() -> Self { Self { tex: 0, tried: false } }

    /// Decode and upload the logo once, on the frame thread. It is the chevron cropped out of `pkg/splash.png` (148x200 at
    /// [`MARK`]), not the whole 1080p picture: decoding and uploading that one stalled the first frames on the TV. Cropped
    /// from the opaque picture, so it sits seamlessly on [`GROUND`].
    fn ensure(&mut self) {
        if self.tried { return; }
        self.tried = true;
        let Some((w, h, rgba)) = plx_gfx::img::img_decode_owned(include_bytes!("splash_mark.png")) else { return };
        self.tex = plx_gfx::img::img_upload_rgba(rgba.as_ptr(), w as std::os::raw::c_int, h as std::os::raw::c_int);
    }

    /// Draw the splash over the whole panel at `alpha`, its dots pulsing at `ms`.
    pub(crate) fn draw(&mut self, alpha: f32, ms: u64) {
        if alpha <= 0.0 { return; }
        self.ensure();
        plx_gfx::gfx::clip_clear();
        let p = Painter::root().alpha(alpha.clamp(0.0, 1.0));
        p.rrect(Rect::FULL, 0.0, 0.0, GROUND);
        if self.tex != 0 {
            p.tex(self.tex, Rect::new(MARK.0, MARK.1, MARK.2, MARK.3), 0.0, [1.0; 4]);
        }
        let accent = plx_ui::theme::ACCENT();
        let x0 = 960.0 - DOT_GAP;
        for index in 0..3 {
            let (a, scale) = dot(index, ms);
            let d = DOT_D * scale;
            let r = Rect::new(x0 + DOT_GAP * index as f32 - d * 0.5, DOTS_Y - d * 0.5, d, d);
            p.rrect(r, d * 0.5, d * 0.5, [accent[0], accent[1], accent[2], accent[3] * a]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dots_pulse_in_range_and_each_trails_the_one_before() {
        for ms in (0..PULSE_MS * 2).step_by(37) {
            for index in 0..3 {
                let (a, s) = dot(index, ms);
                assert!((0.25..=1.0).contains(&a) && (0.7..=1.0).contains(&s), "dot {index} at {ms}: {a} {s}");
            }
        }
        let peak = |index: usize| (0..PULSE_MS).max_by(|x, y| dot(index, *x).0.total_cmp(&dot(index, *y).0)).unwrap();
        let (p0, p1, p2) = (peak(0), peak(1), peak(2));
        let behind = |from: u64, to: u64| (to + PULSE_MS - from) % PULSE_MS;
        assert!((behind(p0, p1) as i64 - (PULSE_MS / 3) as i64).abs() < 30, "second dot a third behind: {p0} {p1}");
        assert!((behind(p1, p2) as i64 - (PULSE_MS / 3) as i64).abs() < 30, "third dot a third behind: {p1} {p2}");
    }

    #[test]
    fn the_pulse_repeats_every_period() {
        for index in 0..3 { assert_eq!(dot(index, 100), dot(index, 100 + PULSE_MS)); }
    }
}
