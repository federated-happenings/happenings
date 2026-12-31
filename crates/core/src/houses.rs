//! One website, several houses (ADR 0038): which of them does a text mean?
//!
//! Nothing is guessed. What does not say it clearly stays [`Where::Unknown`], and a person is
//! asked.

/// A house as people wrote it down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct House {
    pub id: String,
    pub name: String,
    /// Street and number, if known.
    pub street: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Where {
    /// The id of the house.
    In(String),
    /// More than one, by their names: "K20 und K21".
    Several(String),
    Unknown,
}

/// Next to a title stand dates and subtitles. A longer line is text already.
const PARAGRAPH: usize = 120;
const BESIDE: usize = 6;
/// Words between two houses that both are meant.
const JOINING: [&str; 10] = [
    "und", "and", "in", "im", "at", "beide", "beiden", "both", "der", "the",
];

/// Rooms that carry the name of their house in front.
const ROOMS: [&str; 7] = [
    "foyer", "café", "cafe", "saal", "garten", "kasse", "eingang",
];

fn words(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace("strasse", "straße");
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| match w.strip_suffix("straße") {
            // "Barer Str. 40" and "Barer Straße 40", "Luisenstr. 12" and "Luisenstraße 12".
            Some(stem) => format!("{stem}str"),
            None => w.to_owned(),
        })
        .collect()
}

/// "in der Alten Galerie" is the "Alte Galerie".
fn same(word: &str, sign: &str) -> bool {
    word == sign || (sign.ends_with('e') && word.strip_suffix('n') == Some(sign))
}

/// The houses a text names, by name or street, in the order of the list. The second value is
/// what is left of the text without them.
fn named<'a>(text: &str, houses: &'a [House]) -> (Vec<&'a House>, Vec<String>) {
    let mut left = words(text);
    let mut signs: Vec<(Vec<String>, &House)> = houses
        .iter()
        .flat_map(|h| [(words(&h.name), h), (words(&h.street), h)])
        .filter(|(w, _)| !w.is_empty())
        .collect();
    // "Neue Galerie Nord" is not also the "Neue Galerie".
    signs.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
    let mut found: Vec<&House> = Vec::new();
    for (sign, house) in signs {
        let is = |w: &[String]| w.iter().zip(&sign).all(|(w, s)| same(w, s));
        while let Some(at) = left.windows(sign.len()).position(is) {
            left.splice(at..at + sign.len(), [String::new()]);
            if !found.contains(&house) {
                found.push(house);
            }
        }
    }
    let place = |h: &&House| houses.iter().position(|o| o.id == h.id);
    found.sort_by_key(place);
    left.retain(|w| !w.is_empty());
    (found, left)
}

/// "K20 und K21", "A, B und C".
pub fn together(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} und {last}", first.join(", ")),
    }
}

/// What a source prints as the place of an event.
pub fn printed(place: &str, houses: &[House]) -> Where {
    match named(place, houses).0.as_slice() {
        [] => Where::Unknown,
        [one] => Where::In(one.id.clone()),
        all => Where::Several(together(
            &all.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(),
        )),
    }
}

/// Which house a title names, by itself or by one of its rooms: "im Museumsfoyer" is in the only
/// house whose name ends in "Museum".
pub fn in_title(title: &str, houses: &[House]) -> Where {
    let found = printed(title, houses);
    if found != Where::Unknown {
        return found;
    }
    let title = words(title);
    let has_room = |h: &&House| {
        words(&h.name).last().is_some_and(|kind| {
            title.iter().any(|w| {
                let room = w.strip_prefix(kind.as_str());
                room.is_some_and(|r| ROOMS.contains(&r.strip_prefix('s').unwrap_or(r)))
            })
        })
    };
    match houses
        .iter()
        .filter(has_room)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [one] => Where::In(one.id.clone()),
        _ => Where::Unknown,
    }
}

/// Where all of these are. `Unknown` if there are none or they are not in the same place.
pub fn agreed(all: &[Where]) -> Where {
    match all {
        [first, rest @ ..] if rest.iter().all(|w| w == first) => first.clone(),
        _ => Where::Unknown,
    }
}

/// A line that says nothing but where: "K20 und K21".
fn both(line: &str, houses: &[House]) -> Option<Where> {
    let (found, left) = named(line, houses);
    let plain = |w: &String| {
        JOINING.contains(&w.as_str()) || w.chars().all(|c| c.is_ascii_digit()) || w.len() < 2
    };
    (found.len() > 1 && left.iter().all(plain)).then(|| printed(line, houses))
}

/// What the page of an event says. `beside`: what follows its main heading. `summary`: how the
/// page describes itself. `body`: its text without menus and footer.
pub fn on_page(beside: &str, summary: &str, body: &str, houses: &[House]) -> Where {
    let near = beside
        .lines()
        .take_while(|l| l.chars().count() < PARAGRAPH)
        .take(BESIDE);
    for line in near {
        match named(line, houses).0.as_slice() {
            [one] => return Where::In(one.id.clone()),
            [] => {}
            // A notice about opening hours names all of them, too.
            _ => {
                if let Some(all) = both(line, houses) {
                    return all;
                }
            }
        }
    }
    // Many websites describe all their pages with the same words, and those name every house.
    if let Where::In(id) = printed(summary, houses) {
        return Where::In(id);
    }
    let mut often: Vec<(usize, &House)> = houses.iter().map(|h| (0, h)).collect();
    for line in body.lines() {
        if let [one] = named(line, houses).0.as_slice() {
            for (n, h) in &mut often {
                *n += usize::from(h.id == one.id);
            }
        }
    }
    often.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    match often.as_slice() {
        [(n, h), rest @ ..] => {
            let next = rest.first().map_or(0, |r| r.0);
            // Once may be a hint at another exhibition.
            let sure = if next == 0 {
                *n >= 2
            } else {
                *n >= 3 && *n >= 3 * next
            };
            match sure {
                true => Where::In(h.id.clone()),
                false => Where::Unknown,
            }
        }
        [] => Where::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn houses(all: &[(&str, &str)]) -> Vec<House> {
        let house = |(name, street): &(&str, &str)| House {
            id: name.to_lowercase(),
            name: (*name).into(),
            street: (*street).into(),
        };
        all.iter().map(house).collect()
    }

    fn two() -> Vec<House> {
        houses(&[("H1", "Marktplatz 5"), ("H2", "Uferstraße 1")])
    }

    #[test]
    fn a_printed_place() {
        let h = two();
        assert_eq!(printed("H1", &h), Where::In("h1".into()));
        assert_eq!(
            printed("Museum, Uferstr. 1, 40217 Stadt", &h),
            Where::In("h2".into())
        );
        assert_eq!(printed("H2 and H1", &h), Where::Several("H1 und H2".into()));
        assert_eq!(printed("H10", &h), Where::Unknown);
        assert_eq!(printed("", &h), Where::Unknown);
        let (one, two) = (Where::In("h1".into()), Where::In("h2".into()));
        assert_eq!(agreed(&[one.clone(), one.clone()]), one);
        assert_eq!(agreed(&[one, two]), Where::Unknown);
        assert_eq!(agreed(&[]), Where::Unknown);
    }

    #[test]
    fn a_longer_name_is_not_the_shorter_one() {
        let h = houses(&[("Galerie", ""), ("Galerie Nord", "")]);
        assert_eq!(
            printed("Galerie Nord", &h),
            Where::In("galerie nord".into())
        );
        assert_eq!(together(&["A", "B", "C"]), "A, B und C");
        let h = houses(&[("Alte Galerie", ""), ("Neue Galerie", "")]);
        assert_eq!(
            printed("Führung in der Alten Galerie", &h),
            Where::In("alte galerie".into())
        );
    }

    #[test]
    fn a_title_names_a_room() {
        let h = houses(&[
            ("Museum am Tor", ""),
            ("Stadtmuseum", ""),
            ("Kunst-Museum", ""),
        ]);
        let at = |title: &str| in_title(title, &h);
        assert_eq!(
            at("Offene Bühne im Museumsfoyer"),
            Where::In("kunst-museum".into())
        );
        assert_eq!(at("Lesung im Museumsverein"), Where::Unknown);
        assert_eq!(at("Lesung im Foyer"), Where::Unknown);
        assert_eq!(
            at("Führung im Stadtmuseum"),
            Where::In("stadtmuseum".into())
        );
        let h = houses(&[("Altes Museum", ""), ("Neues Museum", "")]);
        assert_eq!(in_title("Im Museumscafé", &h), Where::Unknown, "which one?");
    }

    #[test]
    fn beside_the_title() {
        let h = two();
        let at = |beside: &str| on_page(beside, "", "", &h);
        assert_eq!(at("H2 26.11.2026 bis 4.4.2027"), Where::In("h2".into()));
        assert_eq!(
            at("6. Januar, 18 Uhr\nH1 und H2"),
            Where::Several("H1 und H2".into())
        );
        let notice = "H1 und H2 haben an Neujahr von 11 bis 18 Uhr geöffnet";
        assert_eq!(at(notice), Where::Unknown);
    }

    #[test]
    fn further_down() {
        let h = two();
        let body = "Ansicht, H2, 2026\nH1 und H2 haben offen\nAnsicht, H2, 2026\nH2\nUferstrasse 1";
        let all = "Unsere Ausstellungen in H1 und H2";
        assert_eq!(on_page("", all, body, &h), Where::In("h2".into()));
        assert_eq!(
            on_page("", "Mira Lehn im H1", body, &h),
            Where::In("h1".into())
        );
        // One hint, or as much for one as for the other, is no answer.
        assert_eq!(on_page("", "", "Auch gerade: H1", &h), Where::Unknown);
        assert_eq!(on_page("", "", "H1\nH1\nH2\nH2", &h), Where::Unknown);
    }
}
