//! An event somebody goes to, as a strip among those of the same day.

use crate::labels;
use crate::present::{Poster, Presenter};
use chrono::{DateTime, Utc};
use happenings_core::geo;
use happenings_store::{EventRow, Venue};

pub struct Slip {
    pub p: Poster,
    pub title: String,
    pub maybe: bool,
    pub ticket: Option<bool>,
    /// "mit Jana und Tom"
    pub company: Option<String>,
    /// When tickets go on sale.
    pub sale: Option<String>,
    /// Between this and the one before: walk and overlap.
    pub walk: Option<String>,
    pub clash: Option<String>,
}

impl Slip {
    /// `before`: what comes before it on the same day.
    pub fn new(
        show: &Presenter,
        e: &EventRow,
        before: Option<&EventRow>,
        now: DateTime<Utc>,
    ) -> Slip {
        let person = show.person;
        let p = show.poster(e);
        let (walk, clash) = between(show, before, e);
        Slip {
            walk,
            clash,
            title: p.first(4),
            company: Some(person.company(e.id))
                .filter(|c| !c.is_empty())
                .map(|c| format!("mit {}", labels::together(&c))),
            ticket: person.ticket(e).filter(|bought| *bought || !p.cancelled),
            sale: person.sale(e, now).map(|s| labels::sale(s, now, show.tz)),
            maybe: p.answer == "maybe",
            p,
        }
    }
}

/// The walk from one to the next, and by how much they overlap.
pub fn between(
    show: &Presenter,
    before: Option<&EventRow>,
    e: &EventRow,
) -> (Option<String>, Option<String>) {
    let gap = before.filter(|b| !b.all_day && !e.all_day && !b.is_run());
    (
        gap.and_then(|b| walk(show.world.place(b)?, show.world.place(e)?)),
        gap.and_then(|b| overlap((b.end_date? - e.start_date).num_minutes())),
    )
}

fn walk(a: &Venue, b: &Venue) -> Option<String> {
    let km = geo::distance_km(a.point()?, b.point()?);
    (0.05..6.0).contains(&km).then(|| {
        labels::count(
            geo::walking_minutes(km) as usize,
            "Minute zu Fuß",
            "Minuten zu Fuß",
        )
    })
}

fn overlap(minutes: i64) -> Option<String> {
    match minutes {
        ..=0 => None,
        1..=59 => Some(format!("Überschneidet sich um {minutes} Minuten")),
        _ if minutes % 60 == 0 => Some(format!("Überschneidet sich um {} Std.", minutes / 60)),
        _ => Some(format!(
            "Überschneidet sich um {} Std. {} Min.",
            minutes / 60,
            minutes % 60
        )),
    }
}
