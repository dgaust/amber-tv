//! Where a page stands beside the sidebar, through a route change.

use super::*;

/// Returning from the player to a details page: the dip's floor draws the arriving page with the
/// chrome at alpha 0, and the image captured there is held until the live page takes over. A page
/// that wears the sidebar must stand beside it in that capture too, or it is filmed at the screen's
/// left edge and jumps right when the live page replaces the image.
#[test]
fn a_page_that_wears_the_sidebar_stands_beside_it_even_while_the_chrome_is_dark() {
    assert_eq!(page_shift_for(true, 0.0), PAGE_SHIFT_CLOSED, "the dip's floor has chrome alpha 0");
    assert_eq!(page_shift_for(true, 0.5), PAGE_SHIFT_CLOSED);
    assert_eq!(page_shift_for(true, 1.0), PAGE_SHIFT_CLOSED);
}

/// A page that wears no sidebar (the player) stands at the screen's own edge while the chrome is dark.
#[test]
fn a_page_without_the_sidebar_stands_at_the_screen_edge() {
    assert_eq!(page_shift_for(false, 0.0), 0.0);
}
