//! Does a programme belong to one place? Asked before the first events of a new link are kept
//! (ADR 0063).

use crate::choice::plain;
use crate::EventCandidate;
use std::collections::{HashMap, HashSet};

/// So many places are no longer the rooms of one house.
const PLACES: usize = 8;
/// So many cities are not one place.
const CITIES: usize = 3;
/// So many places that are here already have websites of their own.
const KNOWN: usize = 3;

/// Whose events a page lists, if they are not one place's: the most frequent first.
///
/// `known`: names of other venues, as [`plain`] writes them. A house with a few evenings
/// elsewhere is still one house, so one place with more than half of the events is no doubt.
pub fn many_places(events: &[EventCandidate], known: &HashSet<String>) -> Option<Vec<String>> {
    let places = count(events.iter().filter_map(place));
    let cities = count(events.iter().filter_map(|e| e.city.as_deref()));
    let here = places.iter().filter(|p| known.contains(&plain(p.0)));
    let spread = |all: &[(&str, usize)], least: usize| {
        let sum: usize = all.iter().map(|p| p.1).sum();
        all.len() >= least && all[0].1 * 2 <= sum
    };
    let many = spread(&places, PLACES)
        || spread(&cities, CITIES)
        || (here.count() >= KNOWN && spread(&places, KNOWN));
    // Dates of a tour may name nothing but the city.
    let named = if places.len() > 1 { places } else { cities };
    many.then(|| named.into_iter().map(|p| p.0.to_owned()).collect())
}

/// The house, not the room: "Halle E, Gasteig HP8" on a page, "Hof 12, Luisenstr. 12" in a
/// calendar.
fn place(e: &EventCandidate) -> Option<&str> {
    let all = e.venue_name.as_deref()?;
    let part = match e.provenance.extractor.as_str() {
        "jsonld" => all.rsplit(',').next(),
        _ => all.split(',').next(),
    };
    part.map(str::trim).filter(|p| !plain(p).is_empty())
}

/// Each name once, as it was written first, and how often.
fn count<'a>(names: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<(&str, usize)> = Vec::new();
    for name in names {
        let i = *at.entry(plain(name)).or_insert(out.len());
        match out.get_mut(i) {
            Some(known) => known.1 += 1,
            None => out.push((name, 1)),
        }
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.1));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn at(place: &str, city: &str) -> EventCandidate {
        EventCandidate {
            venue_name: Some(place.to_owned()).filter(|p| !p.is_empty()),
            city: Some(city.to_owned()).filter(|c| !c.is_empty()),
            ..EventCandidate::new("X", Utc::now())
        }
    }

    fn doubt(all: &[EventCandidate], known: &[&str]) -> Option<Vec<String>> {
        many_places(all, &known.iter().map(|k| plain(k)).collect())
    }

    #[test]
    fn a_calendar_of_the_whole_city() {
        let all: Vec<_> = (1..=8)
            .map(|n| at(&format!("Ort {n}, Weg 1"), ""))
            .collect();
        assert_eq!(doubt(&all, &[]).unwrap().len(), 8);
        assert_eq!(doubt(&all[..7], &[]), None);
        // Three of them are here already.
        let known = ["ort 1", "Ort 2", "Ort  3"];
        assert!(doubt(&all[..4], &known).is_some());
        assert_eq!(doubt(&all[..4], &known[..2]), None);
        let tour = [at("", "Köln"), at("", "Berlin"), at("", "Hamburg")];
        assert_eq!(doubt(&tour, &[]).unwrap(), ["Köln", "Berlin", "Hamburg"]);
    }

    #[test]
    fn one_house_with_rooms_and_guests() {
        let mut all: Vec<_> = (1..=9)
            .map(|n| at(&format!("Halle {n}, Gasteig HP8"), "München"))
            .collect();
        for e in &mut all {
            e.provenance.extractor = "jsonld".into();
        }
        assert_eq!(doubt(&all, &[]), None);
        // On the road now and then.
        all.extend([at("Dom", "Köln"), at("Burg", "Berlin")]);
        assert_eq!(doubt(&all, &["Dom", "Burg", "Gasteig HP8"]), None);
        assert_eq!(doubt(&[], &[]), None);
    }
}
