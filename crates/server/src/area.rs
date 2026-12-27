//! How far somebody looks around: their city, the radius, or everything up to the continent.
//!
//! Every step holds what the one before holds. Names are those the map uses in German.

use happenings_core::choice::plain;
use happenings_core::geo::{distance_km, Point};
use happenings_store::{Locality, Settings, Venue};

/// "Region": as far as people go for a good evening.
const REGION_KM: f64 = 50.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Area {
    City,
    /// The radius from the settings.
    #[default]
    Near,
    Region,
    State,
    /// "Westdeutschland"
    Part,
    Country,
    Continent,
}

/// What has to be known about a place to say whether it lies in an area.
#[derive(Debug, Clone, Copy)]
pub struct Spot<'a> {
    pub at: Option<Point>,
    pub city: &'a str,
    pub state: &'a str,
    pub country: &'a str,
}

impl<'a> From<&'a Venue> for Spot<'a> {
    fn from(v: &'a Venue) -> Self {
        Spot {
            at: v.point(),
            city: &v.city,
            state: &v.state,
            country: &v.country,
        }
    }
}

impl<'a> From<&'a Locality> for Spot<'a> {
    fn from(l: &'a Locality) -> Self {
        Spot {
            at: Some(l.at),
            city: &l.city,
            state: &l.state,
            country: &l.country,
        }
    }
}

const PARTS: [(&str, &[&str]); 4] = [
    (
        "Westdeutschland",
        &[
            "Nordrhein-Westfalen",
            "Hessen",
            "Rheinland-Pfalz",
            "Saarland",
        ],
    ),
    (
        "Norddeutschland",
        &[
            "Schleswig-Holstein",
            "Hamburg",
            "Bremen",
            "Niedersachsen",
            "Mecklenburg-Vorpommern",
        ],
    ),
    (
        "Ostdeutschland",
        &[
            "Berlin",
            "Brandenburg",
            "Sachsen",
            "Sachsen-Anhalt",
            "Thüringen",
        ],
    ),
    ("Süddeutschland", &["Bayern", "Baden-Württemberg"]),
];

/// As OpenStreetMap calls them in German.
const EUROPE: [&str; 49] = [
    "Albanien",
    "Andorra",
    "Belarus",
    "Belgien",
    "Belgien / Belgique / België",
    "Bosnien und Herzegowina",
    "Bulgarien",
    "Dänemark",
    "Deutschland",
    "Estland",
    "Färöer",
    "Finnland",
    "Frankreich",
    "Griechenland",
    "Guernsey",
    "Irland",
    "Island",
    "Insel Man",
    "Italien",
    "Jersey",
    "Kosovo",
    "Kroatien",
    "Lettland",
    "Liechtenstein",
    "Litauen",
    "Luxemburg",
    "Malta",
    "Moldau",
    "Monaco",
    "Montenegro",
    "Niederlande",
    "Nordmazedonien",
    "Norwegen",
    "Österreich",
    "Polen",
    "Portugal",
    "Rumänien",
    "Russland",
    "San Marino",
    "Schweden",
    "Schweiz",
    "Serbien",
    "Slowakei",
    "Slowenien",
    "Spanien",
    "Tschechien",
    "Ukraine",
    "Ungarn",
    "Vereinigtes Königreich",
];

fn part(state: &str) -> Option<&'static str> {
    let hit = PARTS.iter().find(|(_, states)| states.contains(&state));
    hit.map(|p| p.0)
}

impl Area {
    pub const ALL: [Area; 7] = [
        Area::City,
        Area::Near,
        Area::Region,
        Area::State,
        Area::Part,
        Area::Country,
        Area::Continent,
    ];

    /// The key in settings and forms.
    pub fn as_str(self) -> &'static str {
        match self {
            Area::City => "stadt",
            Area::Near => "umkreis",
            Area::Region => "region",
            Area::State => "land",
            Area::Part => "gegend",
            Area::Country => "staat",
            Area::Continent => "kontinent",
        }
    }

    pub fn parse(s: &str) -> Area {
        let known = Area::ALL.into_iter().find(|a| a.as_str() == s);
        known.unwrap_or_default()
    }

    /// The chosen one, if it still makes sense where they live now.
    pub fn of(s: &Settings) -> Area {
        let area = Area::parse(&s.area);
        match area.name(s) {
            Some(_) => area,
            None => Area::Near,
        }
    }

    /// What it is called for this person, and what it means. `None`: it says nothing new.
    pub fn name(self, s: &Settings) -> Option<(String, String)> {
        let typed = s.place.split(',').next().unwrap_or_default().trim();
        let home = match typed {
            "" => s.city.as_str(),
            t => t,
        };
        let some = |name: &str| (!name.is_empty()).then(|| (name.to_owned(), String::new()));
        s.lat.and(s.lon)?;
        match self {
            Area::City if s.city.is_empty() => None,
            Area::City => Some((format!("Nur {}", s.city), String::new())),
            Area::Near => Some((
                if home.is_empty() { "Umkreis" } else { home }.to_owned(),
                format!("{} km Umkreis", s.radius_km),
            )),
            Area::Region if s.radius_km >= REGION_KM => None,
            Area::Region => Some(("Region".into(), format!("{REGION_KM} km Umkreis"))),
            // Berlin is both.
            Area::State if s.state == s.city => None,
            Area::State => some(&s.state),
            Area::Part if s.country != "Deutschland" => None,
            Area::Part => some(part(&s.state)?),
            Area::Country if s.country == "-" => None,
            Area::Country => some(&s.country),
            Area::Continent => some(EUROPE.contains(&s.country.as_str()).then_some("Europa")?),
        }
    }

    /// Does it lie in this area, or in a smaller one? Without what the radius alone lets in.
    pub fn holds(self, s: &Settings, spot: Spot) -> bool {
        let home = s.lat.zip(s.lon).map(|(lat, lon)| Point { lat, lon });
        let km = home.zip(spot.at).map(|(a, b)| distance_km(a, b));
        let within = |r: f64| km.is_some_and(|km| km <= r);
        let same = |a: &str, b: &str| !a.is_empty() && a == b;
        let here = match self {
            // "Wuppertal-Elberfeld" is in Wuppertal, "Hagen" is not in "Hagenow".
            Area::City => {
                let (city, there) = (plain(&s.city), format!(" {} ", plain(spot.city)));
                return !city.is_empty() && there.contains(&format!(" {city} "));
            }
            Area::Near => within(s.radius_km),
            Area::Region => within(REGION_KM),
            Area::State => same(&s.state, spot.state),
            Area::Part => {
                s.country == "Deutschland"
                    && part(&s.state).is_some_and(|p| part(spot.state) == Some(p))
            }
            Area::Country => same(&s.country, spot.country),
            Area::Continent => {
                EUROPE.contains(&s.country.as_str()) && EUROPE.contains(&spot.country)
            }
        };
        // Near a border the region reaches into other states.
        here || self > Area::Near
            && Area::ALL
                .into_iter()
                .any(|a| a >= Area::Near && a < self && a.holds(s, spot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> Settings {
        Settings {
            place: "Wuppertal, Luisenstraße".into(),
            lat: Some(51.256),
            lon: Some(7.15),
            city: "Wuppertal".into(),
            state: "Nordrhein-Westfalen".into(),
            country: "Deutschland".into(),
            ..Settings::default()
        }
    }

    fn smallest(s: &Settings, city: &str, state: &str, country: &str, lat: f64, lon: f64) -> Area {
        let spot = Spot {
            at: Some(Point { lat, lon }),
            city,
            state,
            country,
        };
        let holds: Vec<bool> = Area::ALL.iter().map(|a| a.holds(s, spot)).collect();
        let first = holds.iter().position(|h| *h).unwrap();
        assert!(
            holds[first.max(1)..].iter().all(|h| *h),
            "{city}: {holds:?}"
        );
        Area::ALL[first]
    }

    #[test]
    fn every_step_holds_the_one_before() {
        let s = home();
        let nrw = "Nordrhein-Westfalen";
        let de = "Deutschland";
        let at = |c, st, co, lat, lon| smallest(&s, c, st, co, lat, lon);
        assert_eq!(at("Wuppertal-Elberfeld", nrw, de, 51.25, 7.14), Area::City);
        assert_eq!(at("Remscheid", nrw, de, 51.18, 7.19), Area::Near);
        assert_eq!(at("Köln", nrw, de, 50.94, 6.96), Area::Region);
        assert_eq!(at("Münster", nrw, de, 51.96, 7.63), Area::State);
        assert_eq!(
            at("Frankfurt am Main", "Hessen", de, 50.11, 8.68),
            Area::Part
        );
        assert_eq!(at("Hamburg", "Hamburg", de, 53.55, 10.0), Area::Country);
        assert_eq!(
            at("Wien", "Wien", "Österreich", 48.2, 16.37),
            Area::Continent
        );
    }

    #[test]
    fn only_steps_that_say_something() {
        let names = |s: &Settings| {
            let all = Area::ALL.iter().filter_map(|a| a.name(s));
            all.map(|n| n.0).collect::<Vec<_>>().join(", ")
        };
        assert_eq!(
            names(&home()),
            "Nur Wuppertal, Wuppertal, Region, Nordrhein-Westfalen, Westdeutschland, Deutschland, Europa"
        );
        let berlin = Settings {
            place: "Berlin".into(),
            city: "Berlin".into(),
            state: "Berlin".into(),
            ..home()
        };
        assert_eq!(
            names(&berlin),
            "Nur Berlin, Berlin, Region, Ostdeutschland, Deutschland, Europa"
        );
        let nowhere = Settings {
            lat: None,
            area: "staat".into(),
            ..home()
        };
        assert_eq!(names(&nowhere), "");
        assert_eq!(Area::of(&nowhere), Area::Near);
    }
}
