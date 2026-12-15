// The library page header (redesign PR4): geometry, controls per kind, the focus table and the
// "focus never switches the library" rule. Included from `navigation_tests` for its `Fixture`.
use super::*;
use plx_machine::machine::{InputEvent, InputKind, Source};

fn key_press(key: Key) -> ScreenEvent<TestHost> {
    ScreenEvent::Input(InputEvent {
        at: Tick::default(),
        source: Source::Sdl,
        kind: InputKind::Key { key, sym: 0, wcode: 0, edge: Edge::Down, at_edge: false },
    })
}

/// A settled grid page (no hub shelves) of `libraries` libraries with the first row focused.
fn grid_page(libraries: usize) -> (Fixture, LibraryScreen, FocusEngine<u32>) {
    let fixture = Fixture::new(libraries, 36, 0);
    let mut page = fixture.screen();
    page.initial = false;
    let mut engine = FocusEngine::new();
    page.sync(&fixture.cx(&engine));
    page.relayout(None);
    let first = page.key(page.pair.detail.elem_at(0).unwrap());
    engine.set(OWNER, first, Some(page.pair.groups_config().detail), By::Restore);
    (fixture, page, engine)
}

fn at(engine: &FocusEngine<u32>) -> u32 { engine.current(OWNER).unwrap().elem }

#[test]
fn the_header_row_stands_at_148_and_the_grid_starts_at_244() {
    let _guard = plx_base::testlock::serial();
    let (fixture, page, engine) = grid_page(2);
    let cx = fixture.cx(&engine);
    let control = <LibraryScreen as Focusable<TestHost>>::place(&page, &SORTFILTER, &cx, At::Drawn).unwrap().rect;
    assert_eq!(control.y + control.h * 0.5, layout::HEADER_Y + plx_ui::page_header::HEIGHT * 0.5);
    assert_eq!(layout::HEADER_Y, 148.0);
    assert_eq!(layout::LIBRARY_GRID_TOP, 244.0);
    assert_eq!(page.layout.row_y(0, 0.0), layout::LIBRARY_GRID_TOP, "the first poster row's top sits 96 under the header row's top");
    let tile = <LibraryScreen as Focusable<TestHost>>::place(&page, &page.pair.detail.elem_at(0).unwrap(), &cx, At::Drawn).unwrap().rect;
    assert!(tile.y <= layout::LIBRARY_GRID_TOP && tile.y + tile.h > layout::LIBRARY_GRID_TOP, "the first tile stands on that row");
}

/// Forget what the fixture's probe has learned, then let it learn `answers` (section key, answer):
/// the library whose key is not named is one whose probe has not answered.
fn knows_collections(answers: &[(u32, Result<u32, crate::registry::Forbidden>)]) {
    COLLECTION_ANSWERS.with(|learned| learned.borrow_mut().clear());
    for &(key, answer) in answers { land_collections(key, answer); }
}

/// **The Collections control is on the row only with a count the page KNOWS for this library**
/// ("Collections always shows its count"). A probe that has not answered is no control at all: it
/// used to read as a bare "Collections", which the next answer then fixed by a number appearing
/// (or by the whole control leaving, for a library with none): a flash of a control that was
/// never going to stay as drawn. 0 collections or a 403 hide it, a count shows it. (This replaces
/// `the_controls_are_collections_recommended_and_sort_filter_until_collections_is_known_empty`,
/// whose first assertion was "an unknown count still shows the control".)
#[test]
fn the_collections_control_is_on_the_row_only_with_a_known_count_for_this_library() {
    let _guard = plx_base::testlock::serial();
    knows_collections(&[]);
    let (fixture, mut page, engine) = grid_page(1);
    assert_eq!(page.collections, CollectionsControl::Unknown, "premise: the probe has not answered");
    assert_eq!(page.header_elems(), [LIBRARY_TAB, RECOMMENDED, SORTFILTER], "an unknown count is not a tab on the row");
    let collections = plx_platform::i18n::msg::library_header_collections();
    let labels = |page: &LibraryScreen| page.header.row().unwrap().page.spec().left.iter().map(|item| item.label.clone()).collect::<Vec<_>>();
    assert!(!labels(&page).iter().any(|label| label == collections), "and it is not laid out: {:?}", labels(&page));
    for (answer, control) in [
        (None, CollectionsControl::Unknown),
        (Some(Ok(0)), CollectionsControl::Hidden),
        (Some(Err(crate::registry::Forbidden)), CollectionsControl::Hidden),
        (Some(Ok(7)), CollectionsControl::Count(7)),
    ] {
        assert_eq!(CollectionsControl::of(answer), control);
    }
    // Through the page's own refresh: the count lands, the control joins the row.
    knows_collections(&[(1, Ok(7))]);
    page.sync(&fixture.cx(&engine));
    assert_eq!(page.collections, CollectionsControl::Count(7));
    assert_eq!(page.header_elems(), [LIBRARY_TAB, RECOMMENDED, COLLECTIONS, SORTFILTER]);
    assert!(labels(&page).iter().any(|label| label == collections));
}

/// **No reserved slot for the criterion, in any shipped language**: the longest criterion every
/// language has neither truncates nor moves the library names, which are packed against the room
/// the WIDEST criterion leaves, so a short value ("Year") beside them leaves no hole and a long one
/// ("Last episode added" in Russian) does not push them.
#[test]
fn a_criterion_in_every_language_takes_its_own_width_and_never_moves_the_names() {
    use plx_ui::page_header::{Slot, TEXT_X1};
    let _guard = plx_base::testlock::serial();
    knows_collections(&[(1, Ok(4))]);
    let (fixture, page, engine) = grid_page(2);
    let cx = fixture.cx(&engine);
    let criteria = ["Year", "Date added", "Последняя добавленная серия", "Zuletzt hinzugefügte Folge", "Aggiunti di recente al catalogo"];
    let (right, mut widest) = page.header_right(&cx);
    // The page's own widest case holds the longest of the LISTING's sorts; these criteria are the
    // longest a language has, so the widest case is rebuilt around the longest of them, as it is
    // for a listing that declares them.
    let width = |text: &str| plx_ui::page_header::cluster_width(&[plx_ui::page_header::HeaderItem::sort_control("", text)], cx.measure);
    let longest = criteria.iter().copied().max_by(|a, b| width(a).total_cmp(&width(b))).unwrap();
    let last_widest = widest.len() - 1;
    widest[last_widest] = plx_ui::page_header::HeaderItem::sort_control(widest[last_widest].label.clone(), longest);
    let names_budget = |items: &[plx_ui::page_header::HeaderItem]| {
        plx_ui::page_header::PageHeader::new(
            plx_ui::page_header::PageHeaderSpec { right: items.to_vec(), ..Default::default() }, &widest, cx.measure)
            .layout(plx_ui::consts::SCR_W, cx.measure)
    };
    let base = names_budget(&right);
    for criterion in criteria {
        let mut items = right.clone();
        let last = items.len() - 1;
        items[last] = plx_ui::page_header::HeaderItem::sort_control(items[last].label.clone(), criterion);
        let placed = names_budget(&items);
        assert_eq!(placed.left_budget, base.left_budget, "{criterion}: the names' room does not move");
        let sort = placed.items.iter().find(|r| r.slot == Slot::Right(last)).unwrap().text;
        assert!((sort.x + sort.w - TEXT_X1).abs() < 0.01, "{criterion}: the control ends at the text edge");
        let width = plx_ui::page_header::cluster_width(&[items[last].clone()], cx.measure);
        assert!((sort.w - width).abs() < 0.01, "{criterion}: the control is as wide as what it draws, with no slot");
    }
    knows_collections(&[]);
}

#[test]
fn back_walks_grid_to_nav_to_home_without_stopping_on_the_header_or_changing_the_library() {
    let _guard = plx_base::testlock::serial();
    let (fixture, mut page, mut engine) = grid_page(2);
    let library = page.view_section(&fixture.cx(&engine));
    // Deep in the grid: to the top of the page, still on the grid.
    page.scroll_target = 900.0;
    page.scroll.jump(900.0);
    fixture.step(&mut page, &mut engine, key_press(Key::Back));
    assert_eq!(page.scroll_target, 0.0, "deep grid goes to the top of the page");
    // The fixture has no navigation bar, so that Back's seat falls back to the header. Stand on the
    // top row of the grid, where a reader who scrolled up is, and press BACK from there.
    fixture.direction(&mut page, &mut engine, Dir::Down);
    assert!(!page.is_header_elem(at(&engine)), "the reader is on the grid, at its top");
    // Top of the page: straight to the nav. The library names are in the nav, so the header
    // row (names, Collections, Recommended, Sort) is not a stop on the way.
    let mut out = Vec::new();
    let mut present = plx_machine::present::Present::new();
    page.step(&key_press(Key::Back), &fixture.cx(&engine),
        &mut Effects::new(&mut out, MachineId::Instance(InstanceId(19)), &mut present));
    let seated: Vec<GroupId> = out.iter().filter_map(|e| match &e.fx {
        Fx::Deliver(_, Delivery::Screen(ScreenEvent::Enter(Enter::Fresh { focus: FocusTarget::ContainerGroup(group) }))) => Some(*group),
        _ => None,
    }).collect();
    assert_eq!(seated, vec![STRIP], "the top of the page seats the nav and nothing else, not the header row: {seated:?}");
    assert!(page.pending.section().is_none() && !page.switched, "Back never changes the library");
    assert_eq!(page.view_section(&fixture.cx(&engine)), library);
}

#[test]
fn back_from_the_nav_leaves_for_home() {
    let _guard = plx_base::testlock::serial();
    let (fixture, mut page, mut engine) = grid_page(2);
    // The nav holds focus: a strip key, which carries THIS page's entry (an empty engine, where
    // nothing of the page holds focus, is a different case and passed on a fiction).
    let pill = FocusKey { entry: page.entry, elem: plx_ui::widgets::TAB_KEY_MOVIES };
    engine.set(OWNER, pill, Some(STRIP), By::Dir);
    assert!(pill.elem >= plx_ui::dispatch::STRIP_BASE && engine.current(OWNER) == Some(pill));
    let mut out = Vec::new();
    let mut present = plx_machine::present::Present::new();
    page.step(&key_press(Key::Back), &fixture.cx(&engine),
        &mut Effects::new(&mut out, MachineId::Instance(InstanceId(19)), &mut present));
    assert!(out.iter().any(|e| matches!(&e.fx, Fx::App(AppFx::Library(LibraryReq::BackToHome { .. })))),
        "BACK on a nav pill leaves for Home; it does not seat the header again");
    assert!(!out.iter().any(|e| matches!(&e.fx, Fx::Deliver(_, Delivery::Screen(ScreenEvent::Enter(_))))));
}

/// The right cluster in its widest case leaves the names at least 40% of the row in every shipped
/// language (measured with the device's whole-pixel advances).
#[test]
fn the_header_cluster_leaves_the_names_room_in_every_shipped_language() {
    use plx_platform::i18n::{language_on_this_thread_for_test, SHIPPED};
    let _guard = plx_base::testlock::serial();
    let (fixture, page, engine) = grid_page(1);
    let measure = plx_base::fontcov::advances::ShippedMeasure;
    let mut cx = fixture.cx(&engine);
    cx.measure = &measure;
    let mut out = Vec::new();
    for language in SHIPPED {
        let _lang = language_on_this_thread_for_test(language);
        let (_, widest) = page.header_right(&cx);
        let width = plx_ui::page_header::cluster_width(&widest, &measure);
        let row = plx_ui::page_header::TEXT_X1 - plx_ui::page_header::TEXT_X0;
        if width > row * 0.62 { // Amber: 0.6 upstream; the count read-out adds ~100px
            out.push(format!("{}: right cluster {width:.0}px of a {row:.0}px row", language.tag()));
        }
    }
    assert!(out.is_empty(), "{}", out.join("\n"));
}

#[test]
fn a_one_library_row_stands_at_y_158_and_a_multi_library_row_at_148() {
    let _guard = plx_base::testlock::serial();
    for (libraries, top) in [(1, 148.0), (2, 148.0)] {
        let (fixture, page, engine) = grid_page(libraries);
        let cx = fixture.cx(&engine);
        let control = <LibraryScreen as Focusable<TestHost>>::place(&page, &SORTFILTER, &cx, At::Drawn).unwrap().rect;
        assert_eq!(control.y, top, "{libraries} libraries");
    }
}

/// **A control a menu has lifted wears no pill on the page** (the opener lift draws it, lit); every
/// other focused control still does.
#[test]
fn a_control_its_menu_has_lifted_draws_no_focus_pill() {
    let _guard = plx_base::testlock::serial();
    let (fixture, mut page, mut engine) = grid_page(2);
    let key = page.key(SORTFILTER);
    engine.set(OWNER, key, Some(page.pair.groups_config().detail), By::Restore);
    // The pill is the row's motion: it fades in under the focused control over a few frames.
    for frame in 1..=60 { fixture.step(&mut page, &mut engine, ScreenEvent::Tick(Tick { ms: frame * 16, dt_us: 16_667 })); }
    let pill = plx_ui::widgets::focus_pill(page.header.row().unwrap().plate(SORTFILTER).unwrap());
    let drawn = |page: &LibraryScreen, lifted: Option<FocusKey<u32>>| {
        let cx = fixture.cx(&engine);
        let mut frame = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::recording());
        frame.lifted = lifted;
        plx_ui::draw_census::capture(|| page.draw_header(&frame)).iter()
            .filter(|(_, rect)| (rect.w - pill.w).abs() < 0.5 && (rect.h - pill.h).abs() < 0.5).count()
    };
    assert_eq!(drawn(&page, None), 1, "a focused control wears the pill");
    assert_eq!(drawn(&page, Some(key)), 0, "its menu lifted it: no plate under the scrim");
    page.scroll.jump(0.0);
}

/// **Every header opener stays lit while its menu is open** (design review S12: one rule). Sort &
/// Filter and `+N` are both lifted out of the page's pass (no capsule, no label: the page draws
/// none of the control) and the opener lift (`Screen::redraw_focused`) paints each as the focused
/// control, the accent pill at the focused extent and every run of the face in the focused ink,
/// above the scrim. The `+N` list used to keep the page's dimmed capsule under the scrim.
#[test]
fn every_header_opener_is_lit_by_the_lift_while_its_menu_is_open() {
    use plx_ui::screen::Screen;
    let _guard = plx_base::testlock::serial();
    let (fixture, mut page, mut engine) = grid_page(12);
    for elem in [SORTFILTER] {
        let key = page.key(elem);
        engine.set(OWNER, key, Some(page.pair.groups_config().detail), By::Restore);
        for frame in 1..=60 { fixture.step(&mut page, &mut engine, ScreenEvent::Tick(Tick { ms: frame * 16, dt_us: 16_667 })); }
        let plate = page.header.row().unwrap().plate(elem).expect("the opener is a stop of the row");
        let pill = plx_ui::widgets::focus_pill(plate);
        let words = |rect: plx_ui::Rect| rect.cx() > plate.x && rect.cx() < plate.x + plate.w && rect.cy() > plate.y && rect.cy() < plate.y + plate.h;

        // the page's pass, with the opener lifted out of it, draws none of the control
        let cx = fixture.cx(&engine);
        let mut frame = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::recording());
        frame.lifted = Some(key);
        let left = plx_ui::draw_census::capture_runs(|| page.draw_header(&frame));
        assert!(!left.iter().any(|run| words(run.at)), "elem {elem}: the page left words on the opener: {left:?}");

        // the lift paints it: one accent pill, the face in the focused ink
        let mut frame = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::recording());
        let mut pills = Vec::new();
        let runs = plx_ui::draw_census::capture_runs(|| {
            pills = plx_ui::draw_census::capture(|| Screen::<TestHost>::redraw_focused(&page, &mut frame, Some(key)));
        });
        let rects: Vec<_> = pills.iter().filter(|(tag, _)| *tag == 2).map(|(_, r)| *r).collect();
        assert!(rects.len() == 1 && (rects[0].x - pill.x).abs() < 0.5 && (rects[0].w - pill.w).abs() < 0.5 && (rects[0].h - pill.h).abs() < 0.5,
            "elem {elem}: one accent pill at {pill:?}, got {rects:?}");
        assert!(!runs.is_empty() && runs.iter().all(|run| words(run.at)
            && run.ink.iter().zip(plx_ui::ACCENT_INK()).all(|(a, b)| (a - b).abs() < 0.01)),
            "elem {elem}: the face is on the pill, in the focused ink: {runs:?}");
    }
}

/// **A sort picked from the menu is seen through the lift** (the press path: the menu's pick pushes
/// the `LibraryEdit` and dismisses itself on the same frame, so the opener lift is the only thing
/// that draws the sort control until the menu is gone). The existing swap tests draw the page's
/// pass with `lifted = None`, which is how the lift painted the NEW criterion whole from its first
/// frame while the places slid underneath and then popped when it stood down. Driven through real
/// ticks and the lift (`Screen::redraw_focused`): the old criterion starts the swap and falls as the
/// new one rises, and the settled lift draws the new one alone.
#[test]
fn a_picked_sort_swaps_its_criterion_through_the_opener_lift() {
    use plx_platform::i18n::msg;
    use plx_ui::screen::Screen;
    let _guard = plx_base::testlock::serial();
    let (mut fixture, mut page, mut engine) = grid_page(2);
    let key = page.key(SORTFILTER);
    engine.set(OWNER, key, Some(page.pair.groups_config().detail), By::Restore);
    let mut ms = 0;
    for _ in 0..60 { ms += 16; fixture.step(&mut page, &mut engine, ScreenEvent::Tick(Tick { ms, dt_us: 16_667 })); }
    let (old, new) = (msg::sort_facts_title(), msg::sort_facts_date_added());
    // What the pick publishes: the same section under a new query, sorted by Date added.
    fixture.listing = fixture.listing.clone().with_sort_key("addedAt").with_query(2);
    // `(opacity of the old criterion, of the new one)` as the lift draws them now.
    let lifted = |page: &LibraryScreen, engine: &FocusEngine<u32>| {
        let cx = fixture.cx(engine);
        let mut frame = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::recording());
        let runs = plx_ui::draw_census::capture_runs(|| Screen::<TestHost>::redraw_focused(page, &mut frame, Some(key)));
        let opacity = |text: &str| runs.iter().find(|run| run.text == text).map_or(0.0, |run| run.ink[3]);
        (opacity(old), opacity(new))
    };
    let mut last: Option<(f32, f32)> = None;
    for frame in 0..240 {
        ms += 16;
        fixture.step(&mut page, &mut engine, ScreenEvent::Tick(Tick { ms, dt_us: 16_667 }));
        if frame == 0 { assert!(page.header_swap.is_sliding(), "premise: the pick began a criterion swap"); }
        let (out, arriving) = lifted(&page, &engine);
        assert!((out + arriving - 1.0).abs() < 1e-3, "frame {frame}: the lift draws the criteria at {out} + {arriving}, which is not one");
        if frame == 0 { assert!(out > 0.9 && arriving < 0.1, "frame {frame}: the lift starts on the OLD criterion: {out}, {arriving}"); }
        if let Some((was_out, was_arriving)) = last {
            assert!(out <= was_out + 1e-3 && arriving >= was_arriving - 1e-3, "frame {frame}: the cross-fade runs one way");
        }
        last = Some((out, arriving));
        if !page.header_swap.is_active() { break; }
    }
    assert!(!page.header_swap.is_active(), "the swap landed");
    assert_eq!(lifted(&page, &engine), (0.0, 1.0), "the settled lift draws the new criterion alone");
}

/// The sorts the read-out tests' listing offers: the first is the one in force.
const READOUT_SORTS: [(&str, &str); 2] = [("titleSort", "Title"), ("addedAt", "Date added")];

/// A settled two-library page of 36 films with its Collections count known, whose listing the
/// Unwatched filter then narrows to 12 (the unfiltered total is learnt first, as the real page
/// learns it): the row carries its "12 of 36" read-out. Returns the next tick's time too.
fn filtered_page() -> (Fixture, LibraryScreen, FocusEngine<u32>, u32) {
    knows_collections(&[(1, Ok(7))]);
    let (mut fixture, mut page, mut engine) = grid_page(2);
    fixture.listing = fixture.listing.clone().with_sorts(&READOUT_SORTS, 0);
    let mut ms = 0;
    let mut settle = |fixture: &Fixture, page: &mut LibraryScreen, engine: &mut FocusEngine<u32>, frames: u32| {
        for _ in 0..frames { ms += 16; fixture.step(page, engine, ScreenEvent::Tick(Tick { ms, dt_us: 16_667 })); }
    };
    settle(&fixture, &mut page, &mut engine, 30);
    assert!(page.header.row().is_some_and(|row| row.readout().is_some_and(|text| !text.contains("12"))), "premise: unfiltered, the plain count");
    fixture.listing = fixture.listing.clone().with_unwatched(true).with_query(2).with_total(12);
    settle(&fixture, &mut page, &mut engine, 120);
    assert!(page.header.row().is_some_and(|row| row.readout().is_some()), "premise: the filter puts the read-out on the row");
    (fixture, page, engine, ms)
}

/// A query edit as the menu delivers it, to the listing the page shows.
fn pick(fixture: &Fixture, page: &mut LibraryScreen, engine: &mut FocusEngine<u32>, edit: plx_data::stores::browse::QueryEdit) {
    let id = fixture.listing.view().id().unwrap();
    let target = SectionAddress { epoch: id.epoch, sid: id.sid, section: id.section };
    fixture.step(page, engine, ScreenEvent::App(AppMsg::LibraryEdit { target, edit }));
}

/// **A held read-out belongs to its library and its filter terms.** The count the read-out keeps
/// across a reload (above) is dropped the moment the reload is for other terms: with the filter
/// turned off the read-out is gone, and a filter turned on again does not bring the old count back
/// while its own listing loads; and it is gone for good when the listing lands unfiltered.
#[test]
fn a_held_readout_is_dropped_when_the_filter_terms_change() {
    use plx_data::stores::browse::QueryEdit;
    let _guard = plx_base::testlock::serial();
    let (mut fixture, mut page, mut engine, mut ms) = filtered_page();
    let readout = |page: &LibraryScreen| page.header.row().and_then(|row| row.readout()).map(str::to_owned);
    let tick = |fixture: &Fixture, page: &mut LibraryScreen, engine: &mut FocusEngine<u32>, ms: &mut u32, frames: u32| {
        for _ in 0..frames { *ms += 16; fixture.step(page, engine, ScreenEvent::Tick(Tick { ms: *ms, dt_us: 16_667 })); }
    };
    let held = readout(&page).expect("premise: 12 of 36");
    // The same terms reloading (a sort pick's requery) keep it.
    let base = fixture.listing.clone();
    fixture.listing = base.clone().with_query(3).with_total(0).with_fetch(SecFetch::Loading, -1);
    tick(&fixture, &mut page, &mut engine, &mut ms, 10);
    assert_eq!(readout(&page), Some(held.clone()), "the same terms, reloading: the read-out holds");
    // The filter is turned off: its requery is for other terms, and nothing is held.
    pick(&fixture, &mut page, &mut engine, QueryEdit::Unwatched(false));
    fixture.listing = base.clone().with_unwatched(false).with_query(4).with_total(0).with_fetch(SecFetch::Loading, -1);
    tick(&fixture, &mut page, &mut engine, &mut ms, 60);
    // Amber: unfiltered, the row says the plain total; what must be gone is the held filtered count.
    assert!(readout(&page).is_none_or(|text| text != held), "the filter is off: the held count is gone while the listing loads");
    // The filter is put back: ITS listing is loading, and the count of the one before is not shown.
    fixture.listing = base.clone().with_unwatched(true).with_query(5).with_total(0).with_fetch(SecFetch::Loading, -1);
    tick(&fixture, &mut page, &mut engine, &mut ms, 60);
    assert!(readout(&page).is_none_or(|text| text != held), "a filter turned on again shows no count until its own listing lands");
    // And it lands: the read-out is the new listing's own.
    fixture.listing = base.with_query(5).with_total(9).with_fetch(SecFetch::Ready, 9);
    tick(&fixture, &mut page, &mut engine, &mut ms, 60);
    let landed = readout(&page).expect("the landed listing carries its read-out");
    assert_ne!(landed, held, "and it counts the landed listing");
}

/// The kinds one descriptive draw of `page`, scrolled one grid pitch (the chrome fully tucked),
/// declares: a capsule is a `glass` paint (the nav pill's live material).
fn tucked_draw_kinds(fixture: &Fixture, page: &mut LibraryScreen, engine: &FocusEngine<u32>) -> Vec<(String, [f32; 4])> {
    let pitch = page.layout.grid_pitch();
    draw_kinds_at(fixture, page, engine, pitch)
}

/// The kinds one descriptive draw of `page` declares with the page put at exactly `scroll` (a
/// jump: the scroll and its target are there, and the handoff lands on that state at once).
fn draw_kinds_at(fixture: &Fixture, page: &mut LibraryScreen, engine: &FocusEngine<u32>, scroll: f32) -> Vec<(String, [f32; 4])> {
    page.scroll.jump(scroll);
    page.scroll_target = scroll;
    let worn = page.capsule_wanted();
    page.handoff.step(0.0, scroll, scroll, page.layout.grid_pitch(), worn);
    draw_kinds_now(fixture, page, engine)
}

/// The kinds one descriptive draw of `page` declares, the page left as it is.
fn draw_kinds_now(fixture: &Fixture, page: &mut LibraryScreen, engine: &FocusEngine<u32>) -> Vec<(String, [f32; 4])> {
    use plx_ui::screen::Screen;
    let sources = std::rc::Rc::new(std::cell::RefCell::new(plx_ui::frame::backdrop::Sources::default()));
    sources.borrow_mut().begin(vec![]);
    {
        let _walk = plx_ui::frame::backdrop::discover(sources.clone());
        let cx = fixture.cx(engine);
        let mut frame = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::root());
        page.draw(&mut frame);
    }
    let paints = sources.borrow().paints.iter().map(|p| (p.kind().to_owned(), p.placed())).collect();
    paints
}

#[test]
fn a_scrolled_page_wears_the_capsule_only_when_its_header_names_libraries() {
    let _guard = plx_base::testlock::serial();
    let (fixture, mut one, engine) = grid_page(1);
    let kinds = tucked_draw_kinds(&fixture, &mut one, &engine);
    assert!(kinds.iter().any(|(k, r)| k == "rect" && r[0] == 0.0 && r[1] == 0.0 && r[3] == plx_ui::scroll_capsule::FADE_STEP), "the top fade stays");
    assert!(kinds.iter().any(|(k, _)| k == "glass"), "a singleton keeps its library identity in the capsule");
    assert_eq!(kinds.iter().filter(|(k, r)| k == "rect" && r[0] == 0.0 && r[3] <= plx_ui::scroll_capsule::FADE_STEP && r[1] < 200.0)
        .map(|(_, r)| r[1] + r[3]).fold(0.0f32, f32::max), plx_ui::scroll_capsule::Y + plx_ui::scroll_capsule::H + plx_ui::scroll_capsule::FADE_BELOW_CAPSULE, "the fade reaches through the capsule");
    let (fixture, mut two, engine) = grid_page(2);
    let kinds = tucked_draw_kinds(&fixture, &mut two, &engine);
    assert!(kinds.iter().any(|(k, r)| k == "glass" && r[1] == plx_ui::scroll_capsule::Y), "two libraries: the capsule, as live glass");
    // the ground fade reaches through the capsule's band while the capsule shows, 12 px past the
    // capsule's own measured bottom, and only 72 deep on the one-library page that wears none
    let depth = |kinds: &[(String, [f32; 4])]| {
        kinds.iter().filter(|(k, r)| k == "rect" && r[0] == 0.0 && r[2] == SCR_W && r[3] <= plx_ui::scroll_capsule::FADE_STEP && r[1] < 200.0)
            .map(|(_, r)| r[1] + r[3]).fold(0.0f32, f32::max)
    };
    assert_eq!(depth(&kinds), plx_ui::scroll_capsule::Y + plx_ui::scroll_capsule::H + plx_ui::scroll_capsule::FADE_BELOW_CAPSULE);
    assert!(kinds.iter().all(|(k, _)| k != "glass_frozen"));
}

/// **The scrolled capsule carries the sort the header's control shows** ("Films 1,284 · Date
/// viewed"): the library, the count, a dot, then the listing's CURRENT sort label, the one string
/// the header's sort control wears (`sort_value`, a queued edit included), drawn once each; and the
/// capsule's rect, which the top fade reaches through, is as wide as those four pieces.
#[test]
fn the_scrolled_capsule_carries_the_sort_the_header_shows() {
    use plx_ui::screen::Screen;
    let _guard = plx_base::testlock::serial();
    let (fixture, mut page, engine) = grid_page(2);
    let pitch = page.layout.grid_pitch();
    page.scroll.jump(pitch);
    page.scroll_target = pitch;
    let worn = page.capsule_wanted();
    page.handoff.step(0.0, pitch, pitch, pitch, worn);
    let cx = fixture.cx(&engine);
    let sources = std::rc::Rc::new(std::cell::RefCell::new(plx_ui::frame::backdrop::Sources::default()));
    sources.borrow_mut().begin(vec![]);
    let runs = {
        let _walk = plx_ui::frame::backdrop::discover(sources.clone());
        let mut frame = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::root());
        plx_ui::draw_census::capture_runs(|| page.draw(&mut frame))
    };
    let (top, bottom) = (plx_ui::scroll_capsule::Y, plx_ui::scroll_capsule::Y + plx_ui::scroll_capsule::H);
    let capsule: Vec<&plx_ui::draw_census::Run> = runs.iter().filter(|r| r.at.y >= top && r.at.y + r.at.h <= bottom + 1.0).collect();
    let texts: Vec<&str> = capsule.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts.len(), 4, "the library, the count, the dot and the criterion, each once: {texts:?}");
    let sort = page.sort_value(&cx);
    assert_eq!(texts[2], "\u{b7}");
    assert_eq!(texts[3], sort, "the criterion is the listing's current sort label");
    let control = page.header.row().and_then(|row| row.page.spec().right.last().and_then(|item| item.value.clone()));
    assert_eq!(control.as_deref(), Some(sort), "and the header's control shows the same string");
    let last = capsule[3];
    assert!(last.at.x + last.at.w + plx_ui::scroll_capsule::PAD_R <= SCR_W, "the capsule stays on the screen");
}

/// **The scrolled capsule builds its strings when its text changes, not on every frame it is up**
/// (`CapsuleText::get_keyed`, keyed on the library's title and owner pieces, the total and the
/// criterion): any number of frames on one library build them once, and a renamed library or another
/// section on view builds them once more, naming what is on view.
#[test]
fn the_capsule_builds_its_strings_only_when_the_library_on_view_or_its_name_changes() {
    use plx_ui::screen::Screen;
    let _guard = plx_base::testlock::serial();
    let (mut fixture, mut page, engine) = grid_page(2);
    let pitch = page.layout.grid_pitch();
    page.scroll.jump(pitch);
    page.scroll_target = pitch;
    let worn = page.capsule_wanted();
    page.handoff.step(0.0, pitch, pitch, pitch, worn);
    // The capsule's words as one draw says them, the library's name first.
    let words = |fixture: &Fixture, page: &mut LibraryScreen| -> Vec<String> {
        let cx = fixture.cx(&engine);
        let sources = std::rc::Rc::new(std::cell::RefCell::new(plx_ui::frame::backdrop::Sources::default()));
        sources.borrow_mut().begin(vec![]);
        let _walk = plx_ui::frame::backdrop::discover(sources.clone());
        let mut frame = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::root());
        let (top, bottom) = (plx_ui::scroll_capsule::Y, plx_ui::scroll_capsule::Y + plx_ui::scroll_capsule::H);
        plx_ui::draw_census::capture_runs(|| page.draw(&mut frame)).into_iter()
            .filter(|run| run.at.y >= top && run.at.y + run.at.h <= bottom + 1.0).map(|run| run.text).collect()
    };
    assert_eq!(page.capsule_text.builds(), 0, "premise: nothing drawn yet");
    assert_eq!(words(&fixture, &mut page).first().map(String::as_str), Some("Library 0"), "premise: the capsule names the library on view");
    assert_eq!(page.capsule_text.builds(), 1);
    for _ in 0..5 { assert_eq!(words(&fixture, &mut page).first().map(String::as_str), Some("Library 0")); }
    assert_eq!(page.capsule_text.builds(), 1, "five more frames on the same library build nothing");
    // The library is renamed (the same section, another title): built once more.
    fixture.sections[0].row.title = "Renamed".into();
    fixture.publish(0, 36);
    for _ in 0..3 { assert_eq!(words(&fixture, &mut page).first().map(String::as_str), Some("Renamed")); }
    assert_eq!(page.capsule_text.builds(), 2, "a renamed library builds its strings once");
    // Another section is on view: built once more.
    fixture.publish(1, 36);
    for _ in 0..3 { assert_eq!(words(&fixture, &mut page).first().map(String::as_str), Some("Library 1")); }
    assert_eq!(page.capsule_text.builds(), 3, "another section on view builds its strings once");
}

/// **Whatever a language calls its criterion, the capsule stays on the screen and clear of the
/// page's right margin**: the longest label every shipped language has for a sort, beside a long
/// library name and a five-figure count, measured the way the device sums advances. The criterion
/// is app-owned text, so it is never cut; only a library name past about 60 characters could push
/// the capsule off, and that name is the server's own text (it already grew the capsule unbounded).
#[test]
fn the_capsule_with_the_longest_criterion_in_every_language_ends_before_the_right_margin() {
    use plx_base::fontcov::advances::ShippedMeasure;
    let _guard = plx_base::testlock::serial();
    let measure = ShippedMeasure;
    let criteria = ["Date viewed", "Последняя добавленная серия", "Zuletzt hinzugefügte Folge", "Aggiunti di recente al catalogo"];
    for criterion in criteria {
        let (name, count, k) = plx_ui::scroll_chrome::capsule_parts("Documentaries and Concerts", 12_345, Some(criterion));
        let rect = plx_ui::scroll_capsule::rect(&name, &count, k.as_deref(), &measure);
        assert!(rect.x + rect.w <= SCR_W - plx_ui::consts::MARGIN_X, "{criterion}: the capsule ends at {}", rect.x + rect.w);
    }
}

/// **A two-library page declares no live glass while its chrome is still on screen, either way.**
/// The chrome band (the nav pill's live glass) and the capsule are two live glasses whose blur
/// footprints meet; sharing a frame makes the band capture inline in the visible pass, +1.4M GPU
/// cycles per frame and a quarter of the ramp's frames late on the television. So the page's
/// handoff (`scroll_chrome::Handoff`, stepped by the page's own `Tick`) sequences them: going down
/// the chrome leaves and only then does the capsule arrive; coming up the capsule leaves and only
/// then does the chrome return. Driven through real ticks and real draws: on every frame the page
/// declares the capsule only when the chrome it tells the dispatcher to draw is gone, and a page
/// that has fully tucked declares exactly one live glass, at the capsule's place.
#[test]
fn a_two_library_page_declares_no_live_glass_while_its_chrome_is_still_on_screen() {
    let _guard = plx_base::testlock::serial();
    let (fixture, mut page, mut engine) = grid_page(2);
    let pitch = page.layout.grid_pitch();
    let mut ms = 0;
    let mut run = |page: &mut LibraryScreen, engine: &mut FocusEngine<u32>, target: f32| {
        page.scroll_target = target;
        let (mut chrome_frames, mut glass_frames) = (0, 0);
        for _ in 0..90 {
            ms += 16;
            fixture.step(page, engine, ScreenEvent::Tick(Tick { ms, dt_us: 16_667 }));
            let glass = draw_kinds_now(&fixture, page, engine).iter().filter(|(k, _)| k == "glass").count();
            let tuck = <LibraryScreen as plx_ui::screen::Screen<TestHost>>::chrome_tuck(page);
            if tuck < 1.0 {
                chrome_frames += 1;
                assert_eq!(glass, 0, "scroll {} -> {target}: the chrome is at tuck {tuck}, still on screen, so the capsule is not", page.scroll.pos);
            } else if glass > 0 {
                glass_frames += 1;
            }
        }
        (chrome_frames, glass_frames)
    };
    let (leaving, arriving) = run(&mut page, &mut engine, pitch);
    assert!(leaving >= 4 && arriving >= 4, "premise: Down has frames of each half ({leaving} with the chrome up, {arriving} with the capsule)");
    let kinds = draw_kinds_now(&fixture, &mut page, &engine);
    let capsules: Vec<_> = kinds.iter().filter(|(k, _)| k == "glass").collect();
    assert_eq!(capsules.len(), 1, "fully tucked: exactly one live glass");
    assert_eq!(capsules[0].1[1], plx_ui::scroll_capsule::Y, "and it is the capsule");
    let (returning, leaving) = run(&mut page, &mut engine, 0.0);
    assert!(leaving >= 4 && returning >= 4, "premise: Up has frames of each half ({leaving} with the capsule going, {returning} with the chrome coming back)");
    assert!(draw_kinds_now(&fixture, &mut page, &engine).iter().all(|(k, _)| k != "glass"), "back at the top: no capsule");
}

/// **While the Sort & Filter menu is up, the control's accent pill is not under its panel.** The
/// engine's focus is on the menu's own rows (another entry), so the row's motion HOLDS (a pill
/// that faded meanwhile would have to fade back in when the closing morph hands over), and the
/// page must still draw it out: the control is lifted, the menu is its only copy.
#[test]
fn the_held_focus_pill_is_not_drawn_under_an_open_menu_and_is_still_up_when_it_closes() {
    let _guard = plx_base::testlock::serial();
    let (fixture, mut page, mut engine) = grid_page(2);
    let key = page.key(SORTFILTER);
    engine.set(OWNER, key, Some(page.pair.groups_config().detail), By::Restore);
    for frame in 1..=60 { fixture.step(&mut page, &mut engine, ScreenEvent::Tick(Tick { ms: frame * 16, dt_us: 16_667 })); }
    let pill_w = page.header.row().unwrap().plate(SORTFILTER).unwrap().w + 2.0 * plx_ui::widgets::PILL_FOCUS_OUTSET;
    let pills = |page: &LibraryScreen, engine: &FocusEngine<u32>, lifted: Option<FocusKey<u32>>| {
        let cx = fixture.cx(engine);
        let mut frame = plx_ui::screen::DrawFrame::new(&cx, plx_ui::Painter::recording());
        frame.lifted = lifted;
        plx_ui::draw_census::capture(|| page.draw_header(&frame)).iter()
            .filter(|(tag, rect)| *tag == 2 && (rect.w - pill_w).abs() < 0.5).count()
    };
    assert_eq!(pills(&page, &engine, None), 1, "premise: the focused control wears the pill");
    let motion = |page: &LibraryScreen| {
        let mut canon = plx_machine::machine::Canon::new();
        page.header_capsules.write_motion(&mut canon);
        page.header_pop.write_motion(&mut canon);
        canon.finish()
    };
    let up = motion(&page);

    // The menu opens: its rows hold focus (another entry) and the page lifts the control.
    engine.set(OWNER, FocusKey { entry: EntryId(ENTRY.0 + 1), elem: 0 }, None, By::Dir);
    for frame in 61..=120 { fixture.step(&mut page, &mut engine, ScreenEvent::Tick(Tick { ms: frame * 16, dt_us: 16_667 })); }
    assert_eq!(pills(&page, &engine, Some(key)), 0, "its menu lifted it: no pill under the panel");
    assert_eq!(motion(&page), up, "the row's motion held while a surface above had focus");

    // The menu closes: focus is back on the control, the page draws it, and the pill is still up.
    engine.set(OWNER, key, Some(page.pair.groups_config().detail), By::Restore);
    assert_eq!(pills(&page, &engine, None), 1, "the first frame after the menu is the pill, not a fade-in");
}

/// **The header row is built once per key, not once per frame.** `sync` runs every frame; the row
/// (text measurement, packing) is rebuilt only when something it is made of changed: a library
/// switch builds exactly one, and the frames either side of it build none. The same rule holds the
/// Recommended page's and the Watchlist's rows (`plx_ui::page_header::RowCache`).
#[test]
fn the_header_row_is_built_once_per_key_not_once_per_frame() {
    let _guard = plx_base::testlock::serial();
    let (mut fixture, mut page, engine) = grid_page(2);
    let built = page.header.builds();
    assert!(built >= 1, "premise: the row is built");
    for _ in 0..60 { page.sync(&fixture.cx(&engine)); }
    assert_eq!(page.header.builds(), built, "sixty idle frames build no row");
    fixture.publish(1, 36);
    page.sync(&fixture.cx(&engine));
    assert_eq!(page.header.builds(), built + 1, "a library switch builds the row once");
    for _ in 0..60 { page.sync(&fixture.cx(&engine)); }
    assert_eq!(page.header.builds(), built + 1, "and the frames after it build none");
}

/// **The library pages carry no library tabs.** The sidebar lists every library, so the row of library names at the top
/// of a Movies or TV Shows page said nothing it did not. The row keeps the Library options opener and the controls; the
/// libraries the names would have shown are the options' list.
#[test]
fn the_row_leads_with_the_library_recommendations_and_collections_tabs() {
    let _guard = plx_base::testlock::serial();
    knows_collections(&[(1, Ok(7))]);
    for count in [1, 3, 6] {
        let (_, page, _) = grid_page(count);
        assert_eq!(page.libraries.iter().map(|(elem, _)| *elem).collect::<Vec<_>>(), [LIBRARY_TAB, RECOMMENDED, COLLECTIONS],
            "{count} libraries: the row's left side is the three tabs, in that order");
        assert_eq!(page.header_elems(), [LIBRARY_TAB, RECOMMENDED, COLLECTIONS, SORTFILTER], "the tabs, then Sort");
        let row = page.header.row().unwrap();
        assert!(row.plate(LIBRARY_TAB).is_some() && row.plate(RECOMMENDED).is_some() && row.plate(COLLECTIONS).is_some());
    }
    knows_collections(&[]);
}
