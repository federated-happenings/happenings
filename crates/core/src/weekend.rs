//! A weekend for one person: what they said yes to, and the best that fits around it.
//!
//! One thing by day and one in the evening is a full day. Friday begins in the evening.

use crate::geo::{self, Point};
use chrono::{DateTime, Datelike, Days, Duration, NaiveDate, NaiveDateTime, Timelike, Utc};

/// Before this hour it is still the night before.
const MORNING: i64 = 5;
/// From here on it is an evening.
const EVENING: u32 = 17;
/// Between two events if nobody knows how far apart they are.
const UNKNOWN_WAY: i64 = 20;
/// Longer than this nobody likes to walk between two events.
const WALK: i64 = 25;

/// Friday of the weekend that is on or comes next.
pub fn friday(today: NaiveDate) -> NaiveDate {
    let weekday = u64::from(today.weekday().num_days_from_monday());
    let monday = today - Days::new(weekday);
    monday + Days::new(4)
}

/// Half a day of the weekend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slot {
    /// 0 is Friday.
    pub day: u8,
    pub evening: bool,
}

impl Slot {
    /// `None` outside the weekend. Local time.
    pub fn of(at: NaiveDateTime, friday: NaiveDate) -> Option<Slot> {
        let felt = at - Duration::hours(MORNING);
        let day = u8::try_from((felt.date() - friday).num_days()).ok()?;
        let evening = felt.hour() >= EVENING - MORNING as u32;
        (day < 3).then_some(Slot { day, evening })
    }

    /// The day this moment belongs to: a night to the one before.
    pub fn felt(at: NaiveDateTime) -> NaiveDate {
        (at - Duration::hours(MORNING)).date()
    }

    /// On Friday by day most people work.
    pub fn is_free_time(self) -> bool {
        self.day > 0 || self.evening
    }
}

/// An event with its time and place.
#[derive(Debug, Clone, PartialEq)]
pub struct Date {
    pub id: i64,
    pub slot: Slot,
    pub from: DateTime<Utc>,
    pub until: DateTime<Utc>,
    pub at: Option<Point>,
    /// The same evening twice is no plan: its title, who plays.
    pub same: Vec<String>,
}

impl Date {
    /// Can somebody be at both, from beginning to end?
    fn fits(&self, other: &Date) -> bool {
        let way = Duration::minutes(way(self.at, other.at));
        self.until + way <= other.from || other.until + way <= self.from
    }
}

/// Minutes from door to door: on foot if it is near, otherwise by bus or bike.
fn way(a: Option<Point>, b: Option<Point>) -> i64 {
    let (Some(a), Some(b)) = (a, b) else {
        return UNKNOWN_WAY;
    };
    let km = geo::distance_km(a, b);
    match geo::walking_minutes(km) {
        _ if km < 0.05 => 0,
        walk if walk <= WALK => walk,
        _ => 15 + (km * 2.0) as i64,
    }
}

/// Fills the free halves of the days around `settled`. `best` comes in order, the best first.
/// Returns those that were chosen, in order of time.
pub fn fill(settled: &[Date], best: Vec<Date>) -> Vec<Date> {
    let mut chosen: Vec<Date> = Vec::new();
    for date in best {
        let there = || settled.iter().chain(&chosen);
        let fits = date.slot.is_free_time()
            && there().all(|d| d.slot != date.slot && d.fits(&date))
            && !there().any(|d| d.same.iter().any(|s| date.same.contains(s)));
        if fits {
            chosen.push(date);
        }
    }
    chosen.sort_by_key(|d| d.from);
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
    }

    /// 1 January 2027 is a Friday.
    fn date(id: i64, d: u32, from: u32, hours: i64) -> Date {
        let at = day(d).and_hms_opt(from, 0, 0).unwrap();
        Date {
            id,
            slot: Slot::of(at, day(1)).unwrap(),
            from: at.and_utc(),
            until: at.and_utc() + Duration::hours(hours),
            at: None,
            same: vec![format!("t{id}")],
        }
    }

    fn ids(dates: &[Date]) -> Vec<i64> {
        dates.iter().map(|d| d.id).collect()
    }

    #[test]
    fn on_sunday_it_is_still_this_weekend() {
        assert_eq!(friday(day(3)), day(1));
        assert_eq!(friday(day(4)), day(8));
        assert_eq!(friday(day(8)), day(8));
    }

    #[test]
    fn a_night_belongs_to_the_evening_before() {
        let slot = |d, h| Slot::of(day(d).and_hms_opt(h, 30, 0).unwrap(), day(1));
        let friday_night = Slot {
            day: 0,
            evening: true,
        };
        assert_eq!(slot(1, 23), Some(friday_night));
        assert_eq!(slot(2, 1), Some(friday_night));
        assert_eq!(slot(1, 1), None);
        assert_eq!(slot(4, 0).map(|s| s.day), Some(2));
        assert_eq!(slot(4, 9), None);
        assert!(!slot(2, 16).unwrap().evening && slot(2, 17).unwrap().evening);
    }

    #[test]
    fn the_best_fills_what_is_free() {
        let settled = [date(1, 2, 20, 3)];
        let best = vec![
            date(2, 2, 21, 2),
            date(3, 1, 20, 3),
            date(4, 1, 19, 1),
            date(5, 2, 11, 2),
            // By day on Friday.
            date(6, 1, 11, 2),
        ];
        assert_eq!(ids(&fill(&settled, best)), [3, 5]);
    }

    #[test]
    fn nobody_has_to_leave_early() {
        let settled = [date(1, 2, 18, 3)];
        // Ends when the other begins, without a minute for the way.
        assert!(fill(&settled, vec![date(2, 2, 15, 3)]).is_empty());
        assert_eq!(fill(&settled, vec![date(3, 2, 15, 2)]).len(), 1);
        // Friday's night may be so long that it reaches into Saturday.
        let long = [date(1, 1, 23, 14)];
        assert!(fill(&long, vec![date(4, 2, 12, 2)]).is_empty());
    }

    #[test]
    fn the_same_band_is_not_offered_twice() {
        let again = Date {
            same: vec!["t1".into()],
            ..date(2, 2, 20, 2)
        };
        assert_eq!(ids(&fill(&[], vec![date(1, 1, 20, 2), again])), [1]);
    }

    #[test]
    fn far_away_takes_longer() {
        let p = |lat| Some(Point { lat, lon: 7.0 });
        assert_eq!(way(p(51.0), p(51.0)), 0);
        assert!(way(p(51.0), p(51.01)) < 20);
        assert!(way(p(51.0), p(51.3)) > 60);
    }
}
