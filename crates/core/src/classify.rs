//! Guesses the category of an event whose source did not name one.
//!
//! Plain word lists on purpose: cheap, explainable, works without a model (AGENTS.md, rule 8).
//! A source that states a schema.org type always wins.

use crate::SchemaType;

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

#[cfg(test)]
mod tests {
    use super::*;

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
