//! Guesses the category of an event whose source did not name one.
//!
//! Plain word lists on purpose: cheap, explainable, works without a model (AGENTS.md, rule 8).
//! A source that states a schema.org type always wins.

use crate::{EventCandidate, SchemaType};
use chrono::Duration;

const WORDS: &[(SchemaType, &[&str])] = &[
    (
        SchemaType::ExhibitionEvent,
        &["ausstellung", "vernissage", "finissage", "exhibition"],
    ),
    (
        SchemaType::ScreeningEvent,
        &["film", "kino", "screening", "doku"],
    ),
    (
        SchemaType::LiteraryEvent,
        &[
            "lesung",
            "poetry",
            "slam",
            "buchvorstellung",
            "vortrag",
            "diskussion",
            "gespräch",
            "reading",
        ],
    ),
    (
        SchemaType::EducationEvent,
        &["workshop", "kurs", "seminar", "führung", "training"],
    ),
    (
        SchemaType::SaleEvent,
        &["flohmarkt", "markt", "basar", "börse", "market"],
    ),
    (SchemaType::ComedyEvent, &["comedy", "kabarett"]),
    (
        SchemaType::TheaterEvent,
        &[
            "theater",
            "premiere",
            "schauspiel",
            "impro",
            "oper",
            "ballett",
        ],
    ),
    (
        SchemaType::DanceEvent,
        &[
            "party",
            "clubnacht",
            "klubnacht",
            "club night",
            "techno",
            "house",
            "rave",
            "dj",
            "disco",
            "tanzen",
        ],
    ),
    (
        SchemaType::MusicEvent,
        &[
            "konzert",
            "live",
            "band",
            "session",
            "jazz",
            "orchester",
            "chor",
            "tour",
            "concert",
            "album",
        ],
    ),
    (
        SchemaType::SocialEvent,
        &[
            "treff",
            "café",
            "cafe",
            "quiz",
            "stammtisch",
            "offene",
            "repair",
            "plenum",
            "fest",
        ],
    ),
];

/// Looks at the title first; the description only decides when the title says nothing.
pub fn guess(title: &str, description: &str) -> SchemaType {
    // Only in a title: many a musician has "played at festivals".
    if title.to_lowercase().contains("festival") {
        return SchemaType::Festival;
    }
    find(title)
        .or_else(|| find(description))
        .unwrap_or_default()
}

fn find(text: &str) -> Option<SchemaType> {
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).collect();
    WORDS
        .iter()
        .find(|(_, list)| {
            list.iter().any(|w| {
                // Short words must stand alone ("dj"), long ones may be part of a compound ("Kurzfilmabend").
                if w.contains(' ') || w.chars().count() >= 4 {
                    text.contains(w)
                } else {
                    words.contains(w)
                }
            })
        })
        .map(|(t, _)| *t)
}

/// What the name of a museum has in it. Elsewhere a person has to say that it is one.
const MUSEUMS: [&str; 5] = [
    "museum",
    "museen",
    "kunsthalle",
    "kunstsammlung",
    "pinakothek",
];

pub fn is_museum(name: &str) -> bool {
    let name = name.to_lowercase();
    MUSEUMS.iter().any(|w| name.contains(w))
}

/// Open for so long, it is an exhibition, whatever a word in its title made us guess.
const LONG: Duration = Duration::days(14);

/// Beginnings and ends of words that name something to take part in, even if it goes on for weeks.
const TAKE_PART: [&str; 11] = [
    "workshop",
    "kurs",
    "kurse",
    "seminar",
    "festival",
    "führung",
    "führungen",
    "ferienprogramm",
    "tagung",
    "symposium",
    "konferenz",
];
/// They only sound like it.
const SOUNDS_LIKE: [&str; 5] = ["exkurs", "diskurs", "konkurs", "verführung", "verführungen"];

/// One evening or afternoon around an exhibition.
const AROUND: [&str; 12] = [
    "vernissage",
    "finissage",
    "midissage",
    "eröffnung",
    "rundgang",
    "gespräch",
    "konzert",
    "lesung",
    "vortrag",
    "matinee",
    "talk",
    "tour",
];

/// Is it an exhibition, and not something that happens around one? Works without a model: what
/// counts is how long it is open, and the words of its title.
pub fn is_exhibition(e: &EventCandidate) -> bool {
    let title = e.title.to_lowercase();
    let named = |list: &[&str]| {
        title
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !SOUNDS_LIKE.contains(w))
            .any(|w| list.iter().any(|l| w.starts_with(l) || w.ends_with(l)))
    };
    if named(&TAKE_PART) {
        return false;
    }
    let shown = e.schema_type == SchemaType::ExhibitionEvent;
    match e.end_date {
        Some(end) if crate::matching::is_run(e.start_date, e.end_date) => {
            shown || e.schema_type == SchemaType::Event || end - e.start_date >= LONG
        }
        Some(_) => false,
        // Open from a day on, with no last day.
        None => shown && e.all_day && !named(&AROUND),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn lasting(title: &str, hours: i64) -> EventCandidate {
        let now = Utc::now();
        EventCandidate {
            schema_type: guess(title, ""),
            end_date: (hours > 0).then(|| now + Duration::hours(hours)),
            all_day: hours == 0 || hours > 24,
            ..EventCandidate::new(title, now)
        }
    }

    #[test]
    fn exhibitions_are_known_by_how_long_they_are_open() {
        let weeks = 24 * 60;
        for title in [
            "Moiré Moiré",
            "Film als Form",
            "Verführung",
            "Exkurs Farbe",
            "Campendonk",
        ] {
            assert!(is_exhibition(&lasting(title, weeks)), "{title}");
        }
        assert!(is_exhibition(&lasting("Moiré Moiré", 72)));
        assert!(is_exhibition(&lasting("Dauerausstellung", 0)));
        for (title, hours) in [
            ("Führung durch die Ausstellung", 2),
            ("Führung durch die Ausstellung", 0),
            ("Kuratorinnenführungen zur Ausstellung", weeks),
            ("Vernissage: Moiré Moiré", 0),
            ("Ausstellungseröffnung", 0),
            ("Siebdruck-Workshop", 72),
            ("Malkurs", weeks),
            ("Filmtage", 72),
            ("Moiré Moiré", 3),
            ("Moiré Moiré", 0),
        ] {
            assert!(!is_exhibition(&lasting(title, hours)), "{title}, {hours}");
        }
    }

    #[test]
    fn museums_have_it_in_their_name() {
        assert!(is_museum("Von der Heydt-Museum") && is_museum("Kunstsammlung NRW"));
        assert!(!is_museum("Skulpturenpark Waldfrieden") && !is_museum("Hof 12"));
    }

    #[test]
    fn finds_words_inside_compounds() {
        assert_eq!(guess("Kurzfilmabend", ""), SchemaType::ScreeningEvent);
        assert_eq!(guess("Siebdruck-Workshop", ""), SchemaType::EducationEvent);
    }

    #[test]
    fn a_festival_is_no_get_together() {
        assert_eq!(guess("moers festival 2027", ""), SchemaType::Festival);
        assert_eq!(
            guess("Ada Umspann", "Spielt auf vielen Festivals, live."),
            SchemaType::MusicEvent
        );
    }

    #[test]
    fn title_beats_description() {
        assert_eq!(
            guess("Lesung im Hof", "danach Party"),
            SchemaType::LiteraryEvent
        );
    }

    #[test]
    fn stays_neutral_without_a_hint() {
        assert_eq!(guess("Moiré Moiré", ""), SchemaType::Event);
        assert_eq!(guess("Adjektive", ""), SchemaType::Event);
    }
}
