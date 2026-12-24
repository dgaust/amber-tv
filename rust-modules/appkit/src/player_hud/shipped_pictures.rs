//! Amber: what each HUD the app ships looks like, for the Player HUD page: a few rendered frames per
//! HUD (`tools/hud_pictures.py`), one set for each theme's colours. They are compiled in, and go
//! through the shared image source under a content address, as the gallery's previews do; no request
//! is made for them ([`bytes`] answers first).

struct Picture {
    hud: &'static str,
    theme: u8,
    url: &'static str,
    bytes: &'static [u8],
}

macro_rules! picture {
    ($hud:literal, $theme:literal, $sha:literal, $file:literal) => {
        Picture {
            hud: $hud,
            theme: $theme,
            url: concat!("https://amber.invalid/hud/", $sha, ".png"),
            bytes: include_bytes!($file),
        }
    };
}

static PICTURES: &[Picture] = include!("shipped_pictures/table.rs");

/// The frames of the HUD `id` in the colours of `theme` (an index into the palettes), in the order they
/// are shown; empty for a HUD the app does not ship.
pub fn frames(id: &str, theme: u8) -> Vec<&'static str> {
    // OLED black differs from Graphite in its grounds, which a HUD over a film does not show
    let theme = if PICTURES.iter().any(|p| p.theme == theme) { theme } else { 0 };
    PICTURES.iter().filter(|p| p.hud == id && p.theme == theme).map(|p| p.url).collect()
}

/// The image `url` names, when it is one of these.
pub fn bytes(url: &str) -> Option<&'static [u8]> {
    PICTURES.iter().find(|p| p.url == url).map(|p| p.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_hud_has_pictures_in_every_theme() {
        let mut ids = vec!["builtin:classic".to_owned()];
        for package in crate::hud_format::AMBER_CHOICES {
            let crate::hud_format::admit::Admission::Runs(facts) = crate::hud_format::admit::admit(package, "0.10.0") else { panic!("runs") };
            ids.push(facts.id);
        }
        for id in ids {
            for theme in 0..plx_ui::theme::PALETTES.len() as u8 {
                assert!(frames(&id, theme).len() >= 2, "{id} in theme {theme}");
            }
        }
        assert!(frames("org.example.hud", 0).is_empty());
    }

    #[test]
    fn each_picture_is_the_one_its_address_names() {
        for p in PICTURES {
            let name = p.url.rsplit('/').next().unwrap().strip_suffix(".png").unwrap();
            let sha: String = plx_base::sha256::sha256(p.bytes).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(name, sha, "run tools/hud_pictures.py again");
            assert_eq!(bytes(p.url), Some(p.bytes));
        }
    }
}
