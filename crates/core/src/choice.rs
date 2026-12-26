//! Which events of a source people want: a page of tickets lists all cities, a theatre all
//! its series.

use crate::EventCandidate;

/// Does the event have what one of the lines asks for? A line may name several things joined
/// with `+`, then all of them have to be there. No lines: everything fits.
pub fn wanted(e: &EventCandidate, lines: &str) -> bool {
    let said = said(e);
    let mut lines = lines.lines().map(str::trim).filter(|l| !l.is_empty());
    let Some(first) = lines.next() else {
        return true;
    };
    let fits = |line: &str| {
        line.split('+')
            .map(|w| plain(w).trim().to_owned())
            .filter(|w| !w.is_empty())
            .all(|w| said.contains(&w))
    };
    fits(first) || lines.any(fits)
}

/// The first of the cities, separated by commas, that the event names.
pub fn city<'a>(e: &EventCandidate, cities: &'a str) -> Option<&'a str> {
    let said = format!(" {} ", said(e));
    cities
        .split([',', '\n'])
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .find(|c| said.contains(&format!(" {} ", plain(c).trim())))
}

fn said(e: &EventCandidate) -> String {
    let mut all = vec![e.title.as_str()];
    all.extend(e.performers.iter().map(String::as_str));
    all.extend(e.city.as_deref());
    all.extend(e.venue_name.as_deref());
    all.extend(e.description.as_deref());
    plain(&all.join(" "))
}

/// Lower case, with single spaces instead of everything that is no letter or number.
pub fn plain(s: &str) -> String {
    let spaced: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn lines_are_choices_and_plus_means_both() {
        let e = EventCandidate::new("Jana Pareigis zu Gast bei Maja Göpel", Utc::now());
        assert!(wanted(&e, "") && wanted(&e, " \n"));
        assert!(wanted(&e, "Gysi\nGöpel\nKühnert"));
        assert!(wanted(&e, "zu Gast + göpel") && !wanted(&e, "zu Gast + Gysi"));
    }

    #[test]
    fn cities_are_whole_words() {
        let e = EventCandidate::new("FUN FACTS LIVE mit Torsten | KÖLN", Utc::now());
        assert_eq!(city(&e, "Wuppertal, Köln"), Some("Köln"));
        let e = EventCandidate::new("Essen und Trinken in Kölnisch", Utc::now());
        assert_eq!(city(&e, "Köln"), None);
    }
}
