//! Amber: moving between Search and the rest of the app.

use super::*;
#[allow(unused_imports)]
use super::test_support::*;
use plx_data::search::{Item, Kind, Shelf};
use plx_data::stores::search::SearchCmd;
use plx_ui::dispatch::STRIP_BASE;
use plx_ui::widgets::TAB_KEY_SEARCH;

struct Rig { d: Dispatcher<AppHost>, rig: Bridge, at: u32, _session: plx_plex::plex::session::TempSession }

impl Rig {
    fn on_home(tag: &str) -> Self {
        let session = plx_plex::plex::session::TempSession::new(tag);
        session.watching(tag);
        plx_plex::plex::reset_servers_for_test();
        let mut it = Self { d: Dispatcher::<AppHost>::new(), rig: Bridge::for_test(|| 0), at: 0, _session: session };
        super::nav_root(&mut it.d, AppArg::Home);
        it.run(2);
        it
    }
    fn run(&mut self, frames: u32) {
        for _ in 0..frames { self.at += 1; super::frame(&mut self.d, &mut self.rig, tick(self.at), vec![]); }
    }
    /// A press as the loop takes one: the sidebar's own rules first, then the page's.
    fn press(&mut self, key: Key) {
        self.at += 1;
        let ui = match key {
            Key::Left => plx_ui::consts::Key::Left { alt: false }, Key::Right => plx_ui::consts::Key::Right { alt: false },
            Key::Up => plx_ui::consts::Key::Up, Key::Down => plx_ui::consts::Key::Down,
            Key::Back => plx_ui::consts::Key::Back, _ => plx_ui::consts::Key::Ok,
        };
        if !self.rig.rail_return_key(&mut self.d, ui) {
            super::frame(&mut self.d, &mut self.rig, tick(self.at), script_key(key, tick(self.at)));
        }
        self.run(3);
    }
    fn choose_search(&mut self) {
        super::nav_tab(&mut self.d, &mut self.rig, HomeTab::Search, None, None);
        self.run(6);
        assert!(self.d.top_arg() == Some(&AppArg::Search));
    }
    fn answer(&mut self, query: &str) {
        self.rig.search_run(SearchCmd::SetQuery(query.into()));
        self.rig.stores.search.publish_shelves_for_test([Kind::Movie, Kind::Show].into_iter().map(|kind| Shelf {
            epoch: 0, window: Default::default(), kind,
            items: (0..4).map(|i| Item::Media(plx_data::pms::PmsMovie { rk: format!("{kind:?}-{i}"),
                title: format!("{kind:?} {i}"), ..Default::default() })).collect(),
        }).collect());
        self.run(4);
    }
    fn where_is(&self) -> String { content_probe(&self.d, &self.rig) }
    fn in_sidebar(&self) -> bool { self.d.focus().is_some_and(|k| k.elem >= STRIP_BASE) }
}

#[test]
fn choosing_search_opens_an_empty_box_with_the_keyboard_up_and_leaves_it_up() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-arrive");
    t.rig.search_run(SearchCmd::SetQuery("the last one".into()));
    t.choose_search();
    assert!(t.d.input.keyboard, "the keyboard is up");
    assert_eq!(t.rig.keyboard_calls, [true], "and was not taken down again on arrival");
    assert!(t.where_is().contains("zone=Field editing=1"), "{}", t.where_is());
    assert_eq!(t.rig.stores.search.query(), "", "a new search, not the last one");
}

#[test]
fn choosing_search_on_search_returns_to_the_box_with_the_words_still_in_it() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-again");
    t.choose_search();
    t.answer("dune");
    t.press(Key::Down);
    assert!(t.where_is().contains("zone=Results"), "{}", t.where_is());
    t.press(Key::Back);
    assert_eq!(t.d.focus().map(|k| k.elem), Some(TAB_KEY_SEARCH), "Back opens the sidebar on Search");
    t.press(Key::Ok);
    t.run(20);
    assert!(t.where_is().contains("zone=Field editing=1"), "{}", t.where_is());
    assert_eq!(t.rig.stores.search.query(), "dune");
}

#[test]
fn right_from_the_sidebar_returns_to_the_card_that_was_left() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-right");
    t.choose_search();
    t.answer("dune");
    for key in [Key::Down, Key::Down, Key::Right, Key::Right] { t.press(key); }
    let card = t.d.focus();
    assert!(t.where_is().contains("zone=Results") && t.where_is().contains("row=1 col=2"), "{}", t.where_is());
    t.press(Key::Back);
    assert!(t.in_sidebar());
    t.press(Key::Right);
    assert_eq!(t.d.focus(), card, "after Back");
    for _ in 0..3 { t.press(Key::Left); }
    assert!(t.in_sidebar(), "Left off the first card opens it too");
    t.press(Key::Right);
    assert!(t.where_is().contains("row=1 col=0"), "after Left, the card Left was pressed on: {}", t.where_is());
}

#[test]
fn up_at_the_top_of_search_stays_in_the_box() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-up");
    t.choose_search();
    t.answer("dune");
    t.press(Key::Back);
    let field = t.d.focus();
    assert!(!t.in_sidebar(), "the first Back only lowers the keyboard while there are words in the box");
    t.press(Key::Up);
    assert_eq!(t.d.focus(), field);
}

#[test]
fn back_from_an_untouched_search_opens_the_sidebar_in_one_press() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-back");
    t.choose_search();
    t.press(Key::Back);
    assert!(!t.d.input.keyboard);
    assert_eq!(t.d.focus().map(|k| k.elem), Some(TAB_KEY_SEARCH));
    t.press(Key::Back);
    t.run(6);
    assert!(t.d.top_arg() == Some(&AppArg::Home));
}

#[test]
fn finishing_a_search_puts_focus_on_its_first_result() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-finish");
    t.choose_search();
    t.answer("dune");
    t.press(Key::Ok);
    assert!(!t.d.input.keyboard);
    assert!(t.where_is().contains("zone=Results") && t.where_is().contains("row=0 col=0"), "{}", t.where_is());
}

#[test]
fn a_search_finished_before_its_answer_waits_for_it_unless_another_key_is_pressed() {
    let _serial = plx_base::testlock::serial();
    for moved in [false, true] {
        let mut t = Rig::on_home("search-nav-early");
        t.choose_search();
        t.rig.search_run(SearchCmd::SetQuery("dune".into()));
        t.run(3);
        t.press(Key::Ok);
        assert!(t.where_is().contains("zone=Field"), "nothing to land on yet: {}", t.where_is());
        if moved { t.press(Key::Up); }
        t.answer("dune");
        t.run(4);
        assert_eq!(t.where_is().contains("zone=Results"), !moved, "{}", t.where_is());
    }
}

#[test]
fn a_recent_search_goes_to_its_results() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-recent");
    let generation = t.rig.stores.search.snapshot().view().recents().generation();
    t.rig.search_run(SearchCmd::RememberRecent { profile_generation: generation, term: "dune".into() });
    t.choose_search();
    t.press(Key::Down);
    assert!(t.where_is().contains("zone=Recents"), "{}", t.where_is());
    t.press(Key::Ok);
    t.run(20);
    assert_eq!(t.rig.stores.search.query(), "dune");
    t.answer("dune");
    t.run(4);
    assert!(t.where_is().contains("zone=Results"), "{}", t.where_is());
}

#[test]
fn home_also_returns_to_the_card_that_was_left() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-home");
    let entry = t.d.nav.top_page().unwrap().id;
    let Some(card) = t.d.focus().filter(|k| k.elem < STRIP_BASE) else { return };
    t.rig.rail_return_key(&mut t.d, plx_ui::consts::Key::Back);
    t.d.set_focus(Some(FocusKey { entry, elem: plx_ui::widgets::TAB_KEY_HOME }));
    assert!(t.rig.rail_return_key(&mut t.d, plx_ui::consts::Key::Right { alt: false }));
    assert_eq!(t.d.focus(), Some(card));
}

#[test]
fn the_results_stay_up_while_the_next_letter_is_looked_up_and_down_waits_for_the_new_ones() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-held");
    // a server that is asked and has not answered; with none at all a search fails at once
    plx_plex::plex::register_for_test("search-held", "127.0.0.1", 1, "a", "search");
    t.choose_search();
    t.answer("dune");
    t.at += 1;
    let at = tick(t.at);
    super::frame(&mut t.d, &mut t.rig, at, vec![InputEvent { at, source: Source::Sdl,
        kind: InputKind::Text(plx_machine::machine::TextEdit::Commit("s".into())) }]);
    t.run(1);
    assert_eq!(t.rig.stores.search.query(), "dunes");
    assert_eq!(t.rig.stores.search.state(), plx_data::search::State::Searching, "premise: nothing has answered yet");
    assert!(t.where_is().contains("below=Results"), "{}", t.where_is());
    t.press(Key::Down);
    assert!(!t.d.input.keyboard);
    assert!(t.where_is().contains("zone=Field"), "the rows on screen answer the last query, not this one: {}", t.where_is());
    t.answer("dunes");
    assert!(t.where_is().contains("zone=Results") && t.where_is().contains("row=0 col=0"), "{}", t.where_is());
    t.press(Key::Up);
    t.rig.search_run(SearchCmd::SetQuery("d".into()));
    t.run(2);
    assert!(!t.where_is().contains("below=Results"), "too short to search for: nothing stands in for an answer: {}", t.where_is());
    plx_plex::plex::reset_servers_for_test();
}

fn live(rk: &str) -> Shelf {
    Shelf { epoch: 0, window: Default::default(), kind: Kind::Live, items: vec![Item::Media(plx_data::pms::PmsMovie {
        rk: rk.into(), title: "Late News".into(), ..Default::default() })] }
}

#[test]
fn a_programme_on_later_opens_the_guide_and_back_returns_to_the_results() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-live");
    t.choose_search();
    t.rig.search_run(SearchCmd::SetQuery("news".into()));
    t.rig.stores.search.publish_shelves_for_test(vec![live("livetv:9@9999999999")]);
    t.run(4);
    t.press(Key::Ok);
    let card = t.d.focus();
    assert!(t.where_is().contains("zone=Results"), "{}", t.where_is());
    t.press(Key::Ok);
    t.run(20);
    assert!(t.d.top_arg() == Some(&AppArg::LiveTv), "the guide");
    assert_eq!(crate::app::livetv::take_open_at(), Some(("9".into(), 9_999_999_999)), "told where to open");
    assert!(!t.in_sidebar());
    assert!(t.rig.search_result_back(&mut t.d, plx_ui::consts::Key::Back));
    t.run(6);
    assert!(t.d.top_arg() == Some(&AppArg::Search));
    assert_eq!(t.d.focus(), card);
    assert_eq!(t.rig.stores.search.query(), "news");
}

#[test]
fn back_on_a_guide_chosen_from_the_sidebar_is_still_the_guides_own() {
    let _serial = plx_base::testlock::serial();
    let mut t = Rig::on_home("search-nav-guide");
    t.choose_search();
    super::nav_tab(&mut t.d, &mut t.rig, HomeTab::LiveTv, None, None);
    t.run(6);
    assert!(t.d.top_arg() == Some(&AppArg::LiveTv));
    assert!(!t.rig.search_result_back(&mut t.d, plx_ui::consts::Key::Back), "Search is not under it");
}
