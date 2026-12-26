//! Who stands large on the poster: the title or the people (DESIGN.md, Who comes first).

use crate::SchemaType;

/// What leads the poster and what follows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Billing {
    /// The people are the headline and the title is the small print. Empty: the title leads.
    pub first: Vec<String>,
    /// People the title does not name, if the title leads.
    pub with: Vec<String>,
}

/// At concerts and club nights people come for whoever plays, so they lead, unless the title
/// names one of them already. Everywhere else the title says what happens.
pub fn billing(kind: SchemaType, title: &str, people: &[&str]) -> Billing {
    let plain = |s: &str| {
        let words: Vec<String> = s
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        format!(" {} ", words.join(" "))
    };
    let title = plain(title);
    let (named, rest): (Vec<&str>, Vec<&str>) = people
        .iter()
        .filter(|p| !p.trim().is_empty())
        .partition(|p| {
            let p = plain(p);
            p.len() > 2 && title.contains(&p)
        });
    let rest: Vec<String> = rest.into_iter().map(str::to_owned).collect();
    let for_the_people = matches!(kind, SchemaType::MusicEvent | SchemaType::DanceEvent);
    if for_the_people && named.is_empty() {
        Billing {
            first: rest,
            with: Vec::new(),
        }
    } else {
        Billing {
            first: Vec::new(),
            with: rest,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bill(kind: SchemaType, title: &str, people: &[&str]) -> (Vec<String>, Vec<String>) {
        let b = billing(kind, title, people);
        (b.first, b.with)
    }

    #[test]
    fn people_lead_at_a_club_night() {
        let (first, with) = bill(
            SchemaType::DanceEvent,
            "Clubnight",
            &["DJ Nordbahn", "Rasterfeld"],
        );
        assert_eq!(first, ["DJ Nordbahn", "Rasterfeld"]);
        assert!(with.is_empty());
    }

    #[test]
    fn a_title_that_names_them_stays() {
        let (first, with) = bill(
            SchemaType::MusicEvent,
            "Lotte Fluss + Band",
            &["lotte fluss", "Rasterfeld"],
        );
        assert!(first.is_empty());
        assert_eq!(with, ["Rasterfeld"]);
        // Part of a word is not a name.
        assert_eq!(bill(SchemaType::MusicEvent, "Maifest", &["Mai"]).0, ["Mai"]);
    }

    #[test]
    fn a_workshop_is_about_its_subject() {
        let (first, with) = bill(SchemaType::EducationEvent, "Siebdruck", &["Lotte Fluss"]);
        assert!(first.is_empty());
        assert_eq!(with, ["Lotte Fluss"]);
        assert_eq!(
            bill(SchemaType::DanceEvent, "Clubnight", &[]),
            (vec![], vec![])
        );
    }
}
