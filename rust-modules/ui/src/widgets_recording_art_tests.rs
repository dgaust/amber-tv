// A page staged behind a dip is walked through a recording painter; that walk must ASK for the art
// the page will show, so the pictures are resident by the time the page is revealed.
use std::cell::RefCell;

use crate::tex::{self, Source, Warm};
use crate::widgets::{self, Art};
use crate::{Painter, Rect};
use plx_machine::machine::PosterKey;

thread_local! {
    static PROBED: RefCell<Vec<String>> = RefCell::new(Vec::new());
}

struct Spy;
impl Source for Spy {
    fn probe(&self, _: u16, path: &str, _: i32, _: i32, _: bool) -> Option<PosterKey> {
        PROBED.with(|p| p.borrow_mut().push(path.to_owned()));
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
fn a_card_walked_through_a_recording_painter_asks_for_its_art() {
    tex::install(&Spy);
    PROBED.with(|p| p.borrow_mut().clear());
    let r = Rect { x: 0.0, y: 0.0, w: 250.0, h: 375.0 };
    widgets::card(Painter::recording(), r, Art::Thumb { sid: 1, key: "/thumb/7", res: (300, 450) }, 8.0, false, 1.0, 0.0);
    let asked = PROBED.with(|p| p.borrow().clone());
    assert_eq!(asked, vec!["/thumb/7".to_owned()], "the staged page's card asked for its art while it was only recorded");
}
