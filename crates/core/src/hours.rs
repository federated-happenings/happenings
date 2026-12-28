//! When a house is open, as OpenStreetMap writes it: `Tu-Su 11:00-18:00; Th 11:00-20:00; PH off`.
//!
//! The full language of `opening_hours` knows school holidays, sunsets and every second Tuesday.
//! Here only what museums mostly use is understood. Whatever contains more is not understood at
//! all: no answer is better than a closed door.

use chrono::{Datelike, Days, NaiveDate};

const DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// From and until, in minutes since midnight.
pub type Span = (u16, u16);
/// Month and day.
type Date = (u32, u32);

#[derive(Debug, Clone, PartialEq)]
struct Rule {
    /// Empty: all year. The last may be before the first: `Nov-Feb`.
    dates: Vec<(Date, Date)>,
    days: [bool; 7],
    /// On public holidays, too.
    holidays: bool,
    /// Empty: closed.
    spans: Vec<Span>,
    /// After a comma: adds to what was said before instead of replacing it.
    adds: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hours(Vec<Rule>);

/// One day of a house.
#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    /// Empty: closed.
    pub open: Vec<Span>,
    /// It is a holiday, and nothing is said about it.
    pub doubtful: bool,
}

impl Hours {
    pub fn parse(text: &str) -> Option<Hours> {
        let rules = text.split(';').map(str::trim).filter(|r| !r.is_empty());
        let rules: Vec<Vec<Rule>> = rules.map(chain).collect::<Option<_>>()?;
        let rules = rules.concat();
        rules
            .iter()
            .any(|r| !r.spans.is_empty())
            .then_some(Hours(rules))
    }

    /// Later rules replace earlier ones. `german`: whether German holidays count there.
    pub fn on(&self, day: NaiveDate, german: bool) -> Day {
        let holiday = german && is_holiday(day);
        let weekday = day.weekday().num_days_from_monday() as usize;
        let spans = |fits: &dyn Fn(&Rule) -> bool| {
            let mut open: Option<Vec<Span>> = None;
            for r in self.0.iter().filter(|r| r.covers(day) && fits(r)) {
                match &mut open {
                    Some(before) if r.adds => before.extend(&r.spans),
                    _ => open = Some(r.spans.clone()),
                }
            }
            open.map(joined)
        };
        // Said of this very day: then it is sure.
        if let Some(open) = spans(&|r| r.is_dated() && r.days[weekday]) {
            return Day {
                open,
                doubtful: false,
            };
        }
        if let Some(open) = spans(&|r| holiday && r.holidays) {
            // Many open late on these two, even if they have hours for holidays.
            let late = [(1, 1), (12, 25)].contains(&(day.month(), day.day()));
            return Day {
                doubtful: late && !open.is_empty(),
                open,
            };
        }
        Day {
            open: spans(&|r| r.days[weekday]).unwrap_or_default(),
            doubtful: is_special(day, german),
        }
    }
}

impl Rule {
    fn covers(&self, day: NaiveDate) -> bool {
        self.dates.is_empty() || self.dates.iter().any(|d| within(*d, day))
    }

    /// About a few days, not a season.
    fn is_dated(&self) -> bool {
        let few = |(a, b): &(Date, Date)| a.0 == b.0 && b.1 - a.1 < 7;
        !self.dates.is_empty() && self.dates.iter().all(few)
    }
}

/// In order, and one where they overlap.
fn joined(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable();
    let mut out: Vec<Span> = Vec::new();
    for s in spans {
        match out.last_mut() {
            Some(last) if s.0 <= last.1 => last.1 = last.1.max(s.1),
            _ => out.push(s),
        }
    }
    out
}

fn within((from, until): (Date, Date), day: NaiveDate) -> bool {
    let day = (day.month(), day.day());
    match from <= until {
        true => from <= day && day <= until,
        false => from <= day || day <= until,
    }
}

/// Easter Sunday, after Gauss in the version of Butcher.
fn easter(year: i32) -> Option<NaiveDate> {
    let (a, b, c) = (year % 19, year / 100, year % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * m + 114;
    NaiveDate::from_ymd_opt(year, (n / 31) as u32, (n % 31 + 1) as u32)
}

fn after_easter(day: NaiveDate) -> Option<i64> {
    Some((day - easter(day.year())?).num_days())
}

/// A holiday in all of Germany.
fn is_holiday(day: NaiveDate) -> bool {
    let fixed = [(1, 1), (5, 1), (10, 3), (12, 25), (12, 26)];
    let moving = [-2, 1, 39, 50];
    fixed.contains(&(day.month(), day.day()))
        || after_easter(day).is_some_and(|n| moving.contains(&n))
}

/// A day on which many houses do as they like.
fn is_special(day: NaiveDate, german: bool) -> bool {
    let everywhere = [(1, 1), (12, 24), (12, 25), (12, 26), (12, 31)];
    // Carnival, Easter Sunday, Whit Sunday and Corpus Christi, and what some states celebrate.
    let some = [(1, 6), (10, 31), (11, 1)];
    let moving = [-48, 0, 49, 60];
    let date = (day.month(), day.day());
    everywhere.contains(&date)
        || german
            && (is_holiday(day)
                || some.contains(&date)
                || after_easter(day).is_some_and(|n| moving.contains(&n)))
}

/// The days of the week this day is in, Monday first.
pub fn week(day: NaiveDate) -> Vec<NaiveDate> {
    let monday = day - Days::new(day.weekday().num_days_from_monday().into());
    monday.iter_days().take(7).collect()
}

/// What is left to read.
struct Rest<'a>(&'a str);

impl Rest<'_> {
    fn eat(&mut self, what: &str) -> bool {
        match self.0.strip_prefix(what) {
            Some(rest) => {
                self.0 = rest;
                true
            }
            None => false,
        }
    }

    fn space(&mut self) {
        self.0 = self.0.trim_start();
    }

    fn one_of(&mut self, names: &[&str]) -> Option<usize> {
        names.iter().position(|n| self.eat(n))
    }

    fn number(&mut self) -> Option<u32> {
        let end = self.0.bytes().take_while(u8::is_ascii_digit).count();
        let n = self.0[..end].parse().ok().filter(|_| end <= 2)?;
        self.0 = &self.0[end..];
        Some(n)
    }

    /// The day of a month. `10:00` is none.
    fn day(&mut self) -> Option<u32> {
        let before = self.0;
        self.space();
        let day = self.number().filter(|n| (1..=31).contains(n));
        if day.is_none() || self.0.starts_with(':') && self.0[1..].starts_with(char::is_numeric) {
            self.0 = before;
            return None;
        }
        day
    }

    fn time(&mut self) -> Option<u16> {
        let hour = self.number()?;
        let minute = self.eat(":").then(|| self.number())??;
        let all = hour * 60 + minute;
        (minute < 60 && all <= 24 * 60).then_some(all as u16)
    }
}

/// Rules with commas between them: `Tu,We 10:00-18:00, Th 10:00-20:00`.
fn chain(text: &str) -> Option<Vec<Rule>> {
    let text = if text == "24/7" { "00:00-24:00" } else { text };
    let mut rest = Rest(text);
    let mut rules = vec![rule(&mut rest)?];
    rest.space();
    while rest.eat(",") {
        rest.space();
        let next = rule(&mut rest)?;
        // Does the season count for this one, too?
        if next.dates.is_empty() && !rules[0].dates.is_empty() {
            return None;
        }
        rules.push(Rule { adds: true, ..next });
        rest.space();
    }
    rest.0.is_empty().then_some(rules)
}

fn rule(rest: &mut Rest) -> Option<Rule> {
    let dates = dates(rest)?;
    if !dates.is_empty() {
        rest.eat(":");
    }
    rest.space();
    let (mut days, mut holidays, mut any) = ([false; 7], false, false);
    loop {
        if rest.eat("PH") {
            holidays = true;
        } else if let Some(first) = rest.one_of(&DAYS) {
            let last = match rest.eat("-") {
                true => rest.one_of(&DAYS)?,
                false => first,
            };
            let mut d = first;
            days[d] = true;
            while d != last {
                d = (d + 1) % 7;
                days[d] = true;
            }
        } else if any {
            return None;
        } else {
            days = [true; 7];
            break;
        }
        any = true;
        if !rest.eat(",") {
            break;
        }
        rest.space();
    }
    if any {
        rest.eat(":");
    }
    rest.space();
    let mut spans = Vec::new();
    if !rest.eat("off") && !rest.eat("closed") {
        loop {
            let from = rest.time()?;
            let until = rest.eat("-").then(|| rest.time())??;
            // Past midnight is for bars.
            if until <= from {
                return None;
            }
            spans.push((from, until));
            // Another time of the same days, or another rule?
            let more = rest.0.strip_prefix(',').map(str::trim_start);
            match more.filter(|m| m.starts_with(|c: char| c.is_ascii_digit())) {
                Some(more) => rest.0 = more,
                None => break,
            }
        }
    }
    Some(Rule {
        dates,
        days,
        holidays,
        spans,
        adds: false,
    })
}

/// `Mar-Oct`, `Dec 24,25,31`, `Dec 24-Jan 01`. Empty if the rule names none.
fn dates(rest: &mut Rest) -> Option<Vec<(Date, Date)>> {
    let mut out = Vec::new();
    let Some(month) = rest.one_of(&MONTHS) else {
        return Some(out);
    };
    let mut month = month as u32 + 1;
    let mut first = rest.day();
    loop {
        let from = (month, first.unwrap_or(1));
        let until = if rest.eat("-") {
            match rest.one_of(&MONTHS) {
                Some(m) => {
                    month = m as u32 + 1;
                    let day = rest.day();
                    // "Mar 15-Oct" could mean two things.
                    if day.is_some() != first.is_some() {
                        return None;
                    }
                    (month, day.unwrap_or(31))
                }
                None => (month, first.and(rest.day())?),
            }
        } else {
            (month, first.unwrap_or(31))
        };
        // "Dec 24-10" is a slip.
        if from.0 == until.0 && until.1 < from.1 {
            return None;
        }
        out.push((from, until));
        if !rest.eat(",") {
            return Some(out);
        }
        rest.space();
        match rest.one_of(&MONTHS) {
            Some(m) => {
                month = m as u32 + 1;
                first = rest.day();
            }
            None => first = Some(rest.day()?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn open(text: &str, on: &str) -> Vec<Span> {
        Hours::parse(text).unwrap().on(day(on), true).open
    }

    const ELEVEN: u16 = 11 * 60;
    const SIX: u16 = 18 * 60;

    #[test]
    fn later_rules_replace_earlier_ones() {
        let text = "Tu-Su 11:00-18:00; Th 11:00-20:00; Dec 24,25,31 off; PH 12:00-18:00";
        // Tuesday, Thursday, Monday.
        assert_eq!(open(text, "2026-06-09"), [(ELEVEN, SIX)]);
        assert_eq!(open(text, "2026-06-11"), [(ELEVEN, 20 * 60)]);
        assert_eq!(open(text, "2026-06-08"), []);
        assert_eq!(open(text, "2026-12-24"), []);
        // Unity Day.
        assert_eq!(open(text, "2026-10-03"), [(12 * 60, SIX)]);
    }

    #[test]
    fn seasons_and_breaks() {
        let text = "Mar-Oct: Tu-Su 10:00-13:00, 14:00-18:00; Nov-Feb Fr-Su,PH 10:00-17:00";
        assert_eq!(open(text, "2026-06-09").len(), 2);
        assert_eq!(open(text, "2026-01-13"), []);
        assert_eq!(open(text, "2026-01-16"), [(600, 17 * 60)]);
        assert_eq!(
            open("Dec 24-Jan 01 off; 10:00-18:00", "2026-07-01").len(),
            1
        );
        assert_eq!(open("10:00-18:00; Dec 24-Jan 01 off", "2026-12-30"), []);
        assert_eq!(open("Dec 10:00-12:00", "2026-12-08"), [(600, 720)]);
        assert_eq!(open("24/7", "2026-12-08"), [(0, 24 * 60)]);
        assert_eq!(open("Sa-Mo 10:00-12:00", "2026-06-08"), [(600, 720)]);
    }

    #[test]
    fn a_comma_adds_a_rule() {
        // As at Museum Folkwang.
        let text = "Tu,We,Sa,Su 10:00-18:00, Th,Fr 10:00-20:00";
        assert_eq!(open(text, "2026-06-09"), [(600, SIX)]);
        assert_eq!(open(text, "2026-06-11"), [(600, 20 * 60)]);
        assert_eq!(open(text, "2026-06-08"), []);
        let text = "Tu-Su 10:00-18:00, Th 10:00-20:00, Sa 20:00-22:00";
        assert_eq!(open(text, "2026-06-11"), [(600, 20 * 60)]);
        assert_eq!(open(text, "2026-06-13"), [(600, SIX), (1200, 1320)]);
    }

    #[test]
    fn new_year_is_not_like_other_holidays() {
        let h = Hours::parse("Tu-Su,PH 11:00-18:00").unwrap();
        assert!(h.on(day("2027-01-01"), true).doubtful);
        assert!(h.on(day("2026-12-25"), true).doubtful);
        assert!(!h.on(day("2026-12-26"), true).doubtful);
        let h = Hours::parse("Tu-Su 11:00-18:00; PH off").unwrap();
        assert!(!h.on(day("2027-01-01"), true).doubtful);
        let h = Hours::parse("Tu-Su,PH 11:00-18:00; Jan 01 14:00-18:00").unwrap();
        let it = h.on(day("2027-01-01"), true);
        assert_eq!((it.open, it.doubtful), (vec![(840, SIX)], false));
    }

    #[test]
    fn holidays_nobody_speaks_of_are_doubtful() {
        let h = Hours::parse("Tu-Su 11:00-18:00").unwrap();
        // Easter Monday, Good Friday, Corpus Christi, Christmas Eve, any Tuesday.
        for (d, german, doubt) in [
            ("2026-04-06", true, true),
            ("2027-03-26", true, true),
            ("2026-06-04", true, true),
            ("2026-06-04", false, false),
            ("2026-12-24", false, true),
            ("2026-06-09", true, false),
        ] {
            assert_eq!(h.on(day(d), german).doubtful, doubt, "{d}");
        }
        let h = Hours::parse("Tu-Su,PH 11:00-18:00; Dec 24 off").unwrap();
        assert!(!h.on(day("2026-04-06"), true).doubtful);
        assert!(!h.on(day("2026-12-24"), true).doubtful);
        assert_eq!(h.on(day("2026-04-06"), true).open, [(ELEVEN, SIX)]);
    }

    #[test]
    fn what_is_not_understood_is_not_guessed() {
        for text in [
            "",
            "Mo off",
            "by appointment",
            "\"nach Vereinbarung\"",
            "Tu-Su 11:00+",
            "Th[1] 11:00-22:00",
            "Tu-Su sunrise-sunset",
            "SH 10:00-12:00",
            "Fr 22:00-05:00",
            "Tu-Su 11:00-18:00 || \"nach Vereinbarung\"",
            "Mar-Oct Tu-Su 11:00-18:00, Mo 10:00-12:00",
            "Tu-Su 11:00-18:00, nach Vereinbarung",
            "2026 Dec 24 off; 10:00-12:00",
            "Mar 15-Oct 10:00-12:00",
            "Dec 24-10 off; 10:00-12:00",
            "Tü 1:00-2:00",
            "Mo-Fr",
        ] {
            assert_eq!(Hours::parse(text), None, "{text}");
        }
    }
}
