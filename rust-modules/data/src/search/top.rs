//! The Top results row: the answer first, whatever kind of thing it is.
//!
//! The shelves are fixed in order and ranked inside by each server, whose ranking also counts
//! matches in a summary or a cast list: "gran" put two films that mention a gran above the episode
//! called "Gran Dillama". On a television, where each letter costs seconds, the title that was typed
//! must be the first card. This row is built from the first cards of every shelf by one question
//! only, how well the NAME matches what was typed, and is left out when it would just repeat the
//! start of the shelf under it.
use super::{Item, Kind, Shelf, Window};

/// Cards in the row: what fits on screen, and a few past it.
const MAX: usize = 10;
/// How far down each shelf the row looks: a server's first answer. Paging a shelf reads further, and
/// must not reshuffle this row.
const DEPTH: usize = super::LIMIT as usize;

/// `text`, lowercased, accents folded, as words of letters and digits.
pub(super) fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' | '\'' | '\u{2019}' => {}
            c if c.is_alphanumeric() => {
                if !open { out.push(String::new()); open = true; }
                if let Some(word) = out.last_mut() { word.push(crate::watchlist::order::fold_accent(c)); }
            }
            _ => open = false,
        }
    }
    out
}

fn article(word: &str) -> bool { matches!(word, "the" | "a" | "an") }

/// How well `name` answers `query`, best first; `None` when the name does not match at all (the
/// server found it by something else). 0 is the name itself, 1 a name that starts with it, 2 one with
/// a later word starting with it, 3 one holding every typed word in any order.
pub(super) fn score(query: &[String], name: &str) -> Option<u8> {
    let name = words(name);
    if query.is_empty() || name.is_empty() { return None; }
    let typed = query.concat();
    // "the simpsons" is found as "simpsons", and "spiderman" as "Spider-Man"
    let starts = if name.len() > 1 && article(&name[0]) { 2 } else { 1 };
    let from = |at: usize| name[at..].concat();
    if (0..starts).any(|at| from(at) == typed) { return Some(0); }
    if (0..starts).any(|at| from(at).starts_with(&typed)) { return Some(1); }
    if (starts..name.len()).any(|at| from(at).starts_with(&typed)) { return Some(2); }
    query.iter().all(|word| name.iter().any(|n| n.starts_with(word.as_str()))).then_some(3)
}

/// Cards of any one kind but films and shows. A library knows thousands of cast members and songs, so two
/// letters match dozens of them and they crowded out every film; their own shelves have them all.
const EACH: usize = 3;

/// Between equal matches a film or a show comes first, then a person, a collection, an artist, an album or
/// what is on Live TV, then one episode or song.
fn class(kind: Kind) -> u8 {
    match kind { Kind::Movie | Kind::Show => 0, Kind::Episode | Kind::Track => 2, _ => 1 }
}

/// The row for `query` over `shelves`, or `None` when it has nothing to add.
pub(super) fn shelf(query: &str, shelves: &[Shelf]) -> Option<Shelf> {
    let query = words(query);
    let mut found: Vec<(u8, u8, usize, usize)> = Vec::new();
    for (row, shelf) in shelves.iter().enumerate() {
        for (at, item) in shelf.items.iter().take(DEPTH).enumerate() {
            if let Some(score) = score(&query, item.title()) { found.push((score, class(shelf.kind), at, row)); }
        }
    }
    found.sort_unstable();
    let mut taken = vec![0; shelves.len()];
    // one song is on its album, the single and every compilation: once an artist is enough here
    let mut songs: Vec<(Vec<String>, &str)> = Vec::new();
    found.retain(|(_, _, at, row)| {
        if let (Kind::Track, Item::Media(song)) = (shelves[*row].kind, &shelves[*row].items[*at]) {
            let song = (words(&song.title), song.show_title.as_str());
            if songs.contains(&song) { return false; }
            songs.push(song);
        }
        taken[*row] += 1;
        taken[*row] <= EACH || matches!(shelves[*row].kind, Kind::Movie | Kind::Show)
    });
    found.truncate(MAX);
    // the start of the first shelf, in its own order: the shelf already says it
    if found.iter().enumerate().all(|(i, (_, _, at, row))| *row == 0 && *at == i) { return None; }
    let items: Vec<Item> = found.iter().map(|(_, _, at, row)| shelves[*row].items[*at].clone()).collect();
    Some(Shelf { kind: Kind::Top, items, window: Window::default(), epoch: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf_of(kind: Kind, names: &[&str]) -> Shelf {
        Shelf { epoch: 0, window: Default::default(), kind, items: names.iter().enumerate().map(|(i, name)| match kind {
            Kind::Person => Item::Tag(super::super::TagHit { name: (*name).into(), id: format!("{i}"), ..Default::default() }),
            _ => Item::Media(crate::pms::PmsMovie { title: (*name).into(), rk: format!("{kind:?}{i}"), ..Default::default() }),
        }).collect() }
    }
    fn top(query: &str, shelves: &[Shelf]) -> Vec<String> {
        shelf(query, shelves).map_or_else(Vec::new, |s| s.items.iter().map(|i| i.title().to_owned()).collect())
    }

    #[test]
    fn the_title_that_was_typed_comes_before_titles_that_only_mention_it() {
        let shelves = [shelf_of(Kind::Movie, &["Nosferatu", "His Girl Friday"]), shelf_of(Kind::Episode, &["Gran Dillama"])];
        assert_eq!(top("gran", &shelves), ["Gran Dillama"], "a match on something other than the name is no top result");
    }

    #[test]
    fn a_better_match_wins_whatever_its_kind() {
        let shelves = [shelf_of(Kind::Movie, &["Rock of Ages", "The Rock"]), shelf_of(Kind::Show, &["Rock"]),
            shelf_of(Kind::Episode, &["Rock Bottom"]), shelf_of(Kind::Person, &["Rock Hudson", "Chris Rock"])];
        assert_eq!(top("rock", &shelves), ["Rock", "The Rock", "Rock of Ages", "Rock Hudson", "Rock Bottom", "Chris Rock"]);
    }

    /// A song is on its album, the single and every compilation: the row names it once an artist.
    #[test]
    fn a_song_on_several_albums_is_one_top_result() {
        let mut songs = shelf_of(Kind::Track, &["Lanterns", "Lanterns", "Lanterns", "Lanterns"]);
        for (item, artist) in songs.items.iter_mut().zip(["Harbour Lights", "Harbour Lights", "Juno Park", "Harbour Lights"]) {
            let Item::Media(card) = item else { unreachable!() };
            card.show_title = artist.into();
        }
        let shelves = [shelf_of(Kind::Album, &["Lanterns Sessions"]), songs];
        let row = shelf("lanterns", &shelves).unwrap();
        let named: Vec<_> = row.items.iter().map(|i| match i { Item::Media(m) => (m.title.as_str(), m.show_title.as_str()), _ => unreachable!() }).collect();
        assert_eq!(named, [("Lanterns", "Harbour Lights"), ("Lanterns", "Juno Park"), ("Lanterns Sessions", "")]);
    }

    #[test]
    fn names_are_matched_the_way_people_type_them() {
        let is = |query: &str, name: &str, want: Option<u8>| assert_eq!(score(&words(query), name), want, "{query} / {name}");
        is("simpsons", "The Simpsons", Some(0));
        is("the simpsons", "The Simpsons", Some(0));
        is("spiderman", "Spider-Man", Some(0));
        is("amelie", "Am\u{e9}lie", Some(0));
        is("oceans", "Ocean\u{2019}s Eleven", Some(1));
        is("dark kni", "The Dark Knight", Some(1));
        is("kni dark", "The Dark Knight", Some(3));
        is("knight", "The Dark Knight", Some(2));
        is("night", "The Dark Knight", None);
        is("--", "Anything", None);
    }

    #[test]
    fn people_do_not_crowd_out_what_there_is_to_watch() {
        let shelves = [shelf_of(Kind::Movie, &["Nosferatu", "Gravity"]), shelf_of(Kind::Episode, &["Gran Dillama"]),
            shelf_of(Kind::Person, &["Greta Gerwig", "Grace Kelly", "Gregory Peck", "Greta Garbo", "Groucho Marx"])];
        assert_eq!(top("gr", &shelves), ["Gravity", "Greta Gerwig", "Grace Kelly", "Gregory Peck", "Gran Dillama"]);
    }

    #[test]
    fn a_row_that_only_repeats_the_first_shelf_is_left_out() {
        assert!(top("si", &[shelf_of(Kind::Movie, &["Sintel", "Singularity", "Nosferatu"])]).is_empty());
        assert!(top("zz", &[shelf_of(Kind::Movie, &["Sintel"])]).is_empty(), "nothing matched by name");
        assert_eq!(top("si", &[shelf_of(Kind::Movie, &["Nosferatu", "Sintel"])]), ["Sintel"]);
    }

    #[test]
    fn the_row_is_bounded_and_looks_only_at_each_shelfs_first_answer() {
        let many: Vec<String> = (0..24).map(|i| format!("Star {i}")).collect();
        let mut names: Vec<&str> = vec!["Nosferatu"];
        names.extend(many.iter().map(String::as_str));
        let shown = top("star", &[shelf_of(Kind::Movie, &names)]);
        assert_eq!(shown.len(), MAX);
        assert_eq!(shown[0], "Star 0");
    }
}
