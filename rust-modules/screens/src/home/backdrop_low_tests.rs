//! **The billboard's backdrop has a small copy that arrives first.** The full picture is the
//! store's biggest request, so it landed a second after everything else and the page jumped when it
//! did (owner, on the TV). Home now asks for a small copy of the same art ahead of it and stands on that
//! until the full picture is resident.

use super::*;
use plx_machine::machine::PosterKey;
use plx_ui::tex::{self, Source, Warm};
use std::cell::RefCell;

thread_local! {
    static ASKED: RefCell<Vec<(String, i32, i32)>> = RefCell::new(Vec::new());
}

struct Spy;
impl Source for Spy {
    fn probe(&self, _: u16, path: &str, w: i32, h: i32, _: bool) -> Option<PosterKey> {
        ASKED.with(|a| a.borrow_mut().push((path.to_owned(), w, h)));
        None
    }
    fn warm(&self, _: u16, _: &str, _: i32, _: i32, _: bool) -> Warm {
        Warm::Known
    }
    fn logo(&self, _: u16, _: &str) -> Option<PosterKey> {
        None
    }
    fn logo_warm(&self, _: u16, _: &str) -> Warm {
        Warm::Known
    }
    fn unresident(&self, _: PosterKey, _: bool) {}
    fn idle(&self) -> bool {
        true
    }
}

#[test]
fn the_small_copy_of_the_backdrop_is_asked_for_before_the_full_picture() {
    tex::install(&Spy);
    ASKED.with(|a| a.borrow_mut().clear());
    let movie = PmsMovie { art: "/library/metadata/5/art/1".into(), ..Default::default() };
    let mut b = Backdrop::new();
    b.bind(Some(HeroRef { item: &movie, source: "" }), None, None, 0.0);
    let asked = ASKED.with(|a| a.borrow().clone());
    let art: Vec<_> = asked.iter().filter(|(p, _, _)| p == "/library/metadata/5/art/1").collect();
    assert_eq!(art.len(), 2, "both sizes of the one picture: {asked:?}");
    assert_eq!((art[0].1, art[0].2), LOW_ART_RES, "the small copy goes first, so it lands first");
    assert_eq!((art[1].1, art[1].2), HERO_ART_RES, "then the full picture");
}

#[test]
fn the_full_picture_replaces_its_small_copy_once_resident() {
    let low = (7, 640.0, 360.0);
    let full = (9, 1600.0, 900.0);
    assert_eq!(resident_or(full, low), full, "the full picture wins when it is up");
    assert_eq!(resident_or((0, 0.0, 0.0), low), low, "until then the small copy stands in");
    assert_eq!(resident_or((0, 0.0, 0.0), (0, 0.0, 0.0)).0, 0, "and with neither there is nothing");
}
