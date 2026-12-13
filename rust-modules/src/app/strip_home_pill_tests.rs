//! The Home pill lands focus in Home's content, like every other pill does.

use super::*;

/// What the Home pill queued for Home's mount, in order.
fn queued(rig: &mut Bridge) -> Vec<plx_screens::registry::HomeCmd> {
    let mut out = Vec::new();
    while let Some(command) = rig.home_commands.pop_front() { out.push(command); }
    out
}

#[test]
fn the_home_pill_seats_the_hero_instead_of_keeping_focus_on_the_strip() {
    use plx_screens::registry::HomeCmd;
    let _guard = plx_base::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    nav_home_pill(&mut d, &mut rig, None);
    assert_eq!(queued(&mut rig), vec![HomeCmd::Hero],
        "a Home pill press must leave focus in the content, not on the pill it was pressed from");
}

/// A press on the Home pill is a fresh arrival, not a return. Home comes back already at the
/// hero: it must not first show where the viewer left it and then slide up from there.
#[test]
fn the_home_pill_arrives_at_the_hero_instead_of_sliding_up_from_the_old_position() {
    use super::test_support::*;
    use plx_screens::registry::HomeCmd;
    let _guard = plx_base::testlock::serial();
    let mut d = Dispatcher::<AppHost>::new();
    let mut rig = Bridge::for_test(|| 0);
    rig.stores.hubs.seed_grid_for_test(3, 4);
    frame(&mut d, &mut rig, AppArg::Home, tick(0), vec![]);
    assert!(rig.home_command(HomeCmd::FocusGrid { row: 1, col: 2 }));
    for i in 1..40 { frame(&mut d, &mut rig, AppArg::Home, tick(i), vec![]); }
    assert!(rig.with_home(&d, |home, _, _| home.snap_pos()).is_some_and(|pos| pos > 0.9),
        "the viewer has scrolled down to the shelves");

    d.nav.tabs.stack.transition = Box::new(plx_ui::containers::transition::Immediate);
    d.request(MachineId::Nav, NavOp::Push(AppArg::Library));
    super::frame(&mut d, &mut rig, tick(40), vec![]);
    nav_home_pill(&mut d, &mut rig, None);

    // Every frame from the first one Home is on top, until the hero is seated: it must already be
    // standing at the hero, never showing the old position for a frame first.
    let mut frames = Vec::new();
    for i in 41..120 {
        super::frame(&mut d, &mut rig, tick(i), vec![]);
        if !d.nav.top_page().is_some_and(|e| e.arg == AppArg::Home) { continue; }
        if let Some((pos, target)) = rig.with_home(&d, |home, _, _| (home.snap_pos(), home.snap_target())) {
            frames.push((pos, target));
            if target == 0.0 { break; }
        }
    }
    assert!(!frames.is_empty(), "Home must come back on top");
    assert!(frames.iter().all(|&(pos, _)| pos == 0.0),
        "the pill press must land on the hero, never showing where Home was left first: {frames:?}");
}
