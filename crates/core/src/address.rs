//! Finds a postal address in the text of a page, such as the imprint of a venue.
//!
//! Looks for a postcode with a city behind it and a street with a number before it, the way
//! addresses are printed in Germany, Austria and Switzerland.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Address {
    /// Street and number.
    pub street: String,
    pub postcode: String,
    pub city: String,
}

/// Words that end a city's name when a page prints everything on one line.
const AFTER: [&str; 14] = [
    "tel",
    "telefon",
    "fon",
    "phone",
    "fax",
    "e",
    "email",
    "mail",
    "deutschland",
    "germany",
    "österreich",
    "schweiz",
    "vertreten",
    "ust",
];

/// All addresses, in the order of the page, each once.
pub fn printed(text: &str) -> Vec<Address> {
    let mut out: Vec<Address> = Vec::new();
    for (_, found) in all(text) {
        if !out.contains(&found) {
            out.push(found);
        }
    }
    out
}

/// Words that head an address without naming a house.
const NO_NAME: [&str; 44] = [
    "adresse",
    "address",
    "anschrift",
    "kontakt",
    "contact",
    "impressum",
    "imprint",
    "besuch",
    "visit",
    "anfahrt",
    "verwaltung",
    "herausgeber",
    "betreiber",
    "vertreten",
    "sitz",
    "post",
    "postanschrift",
    "tel",
    "telefon",
    "shop",
    "presse",
    "verantwortlich",
    "gestaltung",
    "design",
    "webdesign",
    "umsetzung",
    "realisierung",
    "programmierung",
    "konzept",
    "hosting",
    "agentur",
    "datenschutzbeauftragter",
    "information",
    "informationen",
    "service",
    "besucherservice",
    "bildung",
    "vermittlung",
    "education",
    "administration",
    "geschäftsstelle",
    "büro",
    "office",
    "eingang",
];
/// They stay small in a name that was printed in capitals.
const SMALL: [&str; 20] = [
    "der", "die", "das", "des", "dem", "den", "für", "und", "im", "in", "am", "an", "zu", "zur",
    "zum", "von", "vom", "auf", "of", "the",
];

/// Addresses with the name printed with them, for websites of several houses. One address is
/// kept once, with its first name.
pub fn labelled(text: &str) -> Vec<(String, Address)> {
    let mut out: Vec<(String, Address)> = Vec::new();
    for (label, found) in all(text) {
        let same = |a: &Address| (&a.street, &a.postcode) == (&found.street, &found.postcode);
        if let Some(name) = name(&label).filter(|_| !out.iter().any(|(_, a)| same(a))) {
            out.push((name, found));
        }
    }
    let more = siblings(text, &out);
    out.extend(more);
    out
}

/// What heads an address, if it can be the name of a house.
fn name(label: &str) -> Option<String> {
    let label = label.trim_matches(|c: char| !c.is_alphanumeric() && c != ')');
    let (plain, aside) = label.split_once('(').unwrap_or((label, ""));
    let duty = |s: &str| words(s).any(|w| NO_NAME.contains(&w.as_str()));
    let headed = words(plain).next().is_some_and(|w| duty(&w));
    let fits = (2..=60).contains(&label.chars().count())
        && label.chars().any(char::is_alphabetic)
        && !label.contains('@')
        && !headed
        // "Museums of the city (administration)" is where the letters go.
        && !duty(aside);
    fits.then(|| calm(label))
}

fn words(s: &str) -> impl Iterator<Item = String> + '_ {
    let words = s.split(|c: char| !c.is_alphanumeric());
    words.filter(|w| !w.is_empty()).map(str::to_lowercase)
}

/// "HAUS DER KUNST" is "Haus der Kunst". Short words may be letters that stand for something.
fn calm(name: &str) -> String {
    let long = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count() > 3;
    let shouts = !name.chars().any(char::is_lowercase) && name.split_whitespace().any(long);
    if !shouts {
        return name.to_owned();
    }
    let word = |(i, w): (usize, &str)| {
        let small = w.to_lowercase();
        if i > 0 && SMALL.contains(&small.as_str()) {
            return small;
        }
        let part = |p: &str| {
            let mut letters = p.chars();
            match letters.next() {
                Some(first) if long(p) && !p.chars().any(|c| c.is_ascii_digit()) => {
                    format!("{first}{}", letters.as_str().to_lowercase())
                }
                _ => p.to_owned(),
            }
        };
        w.split('-').map(part).collect::<Vec<_>>().join("-")
    };
    let all: Vec<String> = name.split_whitespace().enumerate().map(word).collect();
    all.join(" ")
}

/// A house that is closed often has no address, only its name between those of the others:
/// "Neue Galerie (closed)" beside "Alte Galerie" and "Galerie der Moderne". It has to end with
/// a word that two of them share.
fn siblings(text: &str, known: &[(String, Address)]) -> Vec<(String, Address)> {
    let shared = |word: &String| {
        let with = known.iter().filter(|(n, _)| words(n).any(|w| w == *word));
        word.chars().count() > 4 && with.count() > 1
    };
    let mut out: Vec<(String, Address)> = Vec::new();
    for line in lines(text) {
        let plain = line.split('(').next().unwrap_or_default();
        let parts: Vec<String> = words(plain).collect();
        let [first, .., last] = parts.as_slice() else {
            continue;
        };
        let title = plain.starts_with(char::is_uppercase)
            && parts.len() < 5
            && !SMALL.contains(&first.as_str())
            && shared(last);
        let Some(name) = name(plain).filter(|_| title) else {
            continue;
        };
        let same = |(n, _): &(String, Address)| words(n).eq(parts.iter().cloned());
        if !known.iter().chain(&out).any(same) {
            let nowhere = Address {
                street: String::new(),
                postcode: String::new(),
                city: known[0].1.city.clone(),
            };
            out.push((name, nowhere));
        }
    }
    out
}

/// The lines of a page without the numbers of its links. Some websites encode "&" twice.
fn lines(text: &str) -> Vec<String> {
    let link = |w: &&str| {
        let number = w.strip_prefix('[').and_then(|w| w.strip_suffix(']'));
        number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    text.lines()
        .flat_map(|l| l.split(['|', '•', '·']))
        .map(|l| {
            let words = l.split_whitespace().filter(|w| !link(w));
            words.collect::<Vec<_>>().join(" ").replace("&amp;", "&")
        })
        .filter(|l| !l.is_empty())
        .collect()
}

/// Every address with what stands before it: the rest of its line, or the line above.
fn all(text: &str) -> Vec<(String, Address)> {
    let lines = lines(text);
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let words: Vec<&str> = line.split_whitespace().collect();
        for (n, word) in words.iter().enumerate() {
            let Some(postcode) = postcode(word) else {
                continue;
            };
            let Some(city) = city(&words[n + 1..]) else {
                continue;
            };
            let before = words[..n].join(" ");
            // The line with the street, and which one it is.
            let (at, line) = match (street(&before), i.checked_sub(1)) {
                (None, Some(above)) if before.is_empty() => {
                    // "Barer Straße 27 / Eingang Theresienstraße / 80333 München"
                    let further = above.checked_sub(1).filter(|l| {
                        street(&lines[above]).is_none()
                            && street(&lines[*l]).is_some_and(|s| s.split(' ').any(is_street))
                    });
                    let at = further.unwrap_or(above);
                    (at, lines[at].clone())
                }
                _ => (i, before),
            };
            let Some(street) = street(&line) else {
                continue;
            };
            let rest = line.rfind(&street).map_or("", |s| line[..s].trim());
            let label = match rest {
                "" => at.checked_sub(1).map_or("", |above| &lines[above]),
                rest => rest,
            };
            let found = Address {
                street,
                postcode: postcode.to_owned(),
                city,
            };
            out.push((label.to_owned(), found));
        }
    }
    out
}

/// "42103", "D-42103", "A-1070", "CH-8005". Four digits alone may be a year.
fn postcode(word: &str) -> Option<&str> {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    let (land, digits) = match word.split_once(['-', '–']) {
        Some((l, d)) => (l, d),
        None => ("", word),
    };
    let numeric = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    let fits = match land {
        "" | "D" | "DE" => digits.len() == 5,
        "A" | "AT" | "CH" => digits.len() == 4,
        _ => false,
    };
    (numeric && fits).then_some(digits)
}

fn city(words: &[&str]) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for w in words.iter().take(5) {
        let plain = w.trim_matches(|c: char| !c.is_alphanumeric());
        let small = ["am", "an", "der", "bei", "im", "in", "ob", "vor"].contains(&plain);
        let name = plain.chars().next().is_some_and(char::is_uppercase);
        if AFTER.contains(&plain.to_lowercase().as_str())
            || !(name || (small && !out.is_empty()))
            || plain.chars().any(|c| c.is_ascii_digit())
        {
            break;
        }
        out.push(plain);
        if w.ends_with([',', '.', ';', ':']) {
            break;
        }
    }
    while out
        .last()
        .is_some_and(|w| w.chars().all(char::is_lowercase))
    {
        out.pop();
    }
    (!out.is_empty()).then(|| out.join(" "))
}

/// Is this word surely the name of a street, or its end?
fn is_street(w: &str) -> bool {
    let w = w.to_lowercase();
    let w = w.trim_end_matches('.');
    [
        "straße", "strasse", "str", "platz", "weg", "allee", "gasse", "ufer", "damm", "ring",
    ]
    .iter()
    .any(|e| w.ends_with(e))
}

/// The street at the end of a line: "Hof 12 e. V., Luisenstr. 12a," is "Luisenstr. 12a". A
/// hint may follow: "Luisenstr. 12a, Eingang im Hof".
fn street(line: &str) -> Option<String> {
    let line = line.trim_end_matches(|c: char| !c.is_alphanumeric());
    let mut parts = line.rsplit([',', ':', ';']);
    let last = parts.next()?;
    street_in(last).or_else(|| {
        let before = street_in(parts.next()?)?;
        before.split(' ').any(is_street).then_some(before)
    })
}

fn street_in(part: &str) -> Option<String> {
    let part = part.trim();
    let words: Vec<&str> = part.split_whitespace().collect();
    // The number is the last word, or the last but one: "12 a", "5 – 7".
    let number = words
        .iter()
        .rposition(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    let digits = words[number].bytes().take_while(u8::is_ascii_digit).count();
    if number == 0 || words.len() - number > 3 || digits > 3 || words[number].len() > 9 {
        return None;
    }
    // A name of the house may stand in front, without a comma.
    let from = words[..number]
        .iter()
        .rposition(|w| is_street(w))
        .filter(|i| words[*i].chars().count() > 7)
        .unwrap_or(0);
    let name = &words[from..number];
    let fits = name.len() <= 5 && name[0].starts_with(char::is_alphabetic);
    fits.then(|| words[from..].join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(text: &str) -> String {
        printed(text)
            .first()
            .map(|a| format!("{}|{}|{}", a.street, a.postcode, a.city))
            .unwrap_or_default()
    }

    #[test]
    fn addresses_as_imprints_print_them() {
        for (text, meant) in [
            (
                "Hof 12 e. V.\nLuisenstr. 12\n42103 Wuppertal\nTel. 0202",
                "Luisenstr. 12|42103|Wuppertal",
            ),
            (
                "Widdersdorfer Straße 246, 50825 Köln",
                "Widdersdorfer Straße 246|50825|Köln",
            ),
            (
                "Kellerclub GmbH, Am Alten Markt 5 a, D-60311 Frankfurt am Main, Telefon 1",
                "Am Alten Markt 5 a|60311|Frankfurt am Main",
            ),
            (
                "Museumsplatz 1\nA-1070 Wien Österreich",
                "Museumsplatz 1|1070|Wien",
            ),
            (
                "Adresse: Kirchplatz 3 | 10115 Berlin | Tel",
                "Kirchplatz 3|10115|Berlin",
            ),
            ("Umsatz 2026: 42103 Euro", ""),
            ("Postfach 10 01 01\nBestellnummer 12345 Rot", ""),
        ] {
            assert_eq!(first(text), meant, "{text}");
        }
    }

    #[test]
    fn houses_with_their_names() {
        let text = "Besuch\nH1\nMarktplatz 5\n40213 Düsseldorf\nH2\nUferstraße 1\n40217 Düsseldorf\nKontakt\nUferstraße 1\n40217 Düsseldorf\nAltes Haus, Barer Str. 27, 80333 München";
        let found = labelled(text);
        let names: Vec<_> = found
            .iter()
            .map(|(n, a)| (n.as_str(), a.street.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("H1", "Marktplatz 5"),
                ("H2", "Uferstraße 1"),
                ("Altes Haus", "Barer Str. 27")
            ]
        );
    }

    #[test]
    fn houses_among_offices_and_closed_ones() {
        let text = "BILDUNG & VERMITTLUNG | INFORMATION &amp; SERVICE\nRingstr. 1\n80333 München
ALTE GALERIE [12]\nBarer Straße 7\nEingang Theresienstraße\n80333 München
NEUE GALERIE (derzeit in Sanierung)\nDerzeit geschlossen.
GALERIE DER MODERNE\nBarer Straße 4, Eingang im Hof\n80333 München
MUSEUM LEHN\nTürkenstraße 9\n80333 München
STAATLICHE SAMMLUNGEN\n(Sitz der Verwaltung)\nRingstr. 1\n80333 München
Stiftung Lehn\nDie Galerie\nAlte Galerie";
        let found: Vec<_> = labelled(text)
            .into_iter()
            .map(|(n, a)| format!("{n}, {}, {}", a.street, a.city))
            .collect();
        assert_eq!(
            found,
            [
                "Alte Galerie, Barer Straße 7, München",
                "Galerie der Moderne, Barer Straße 4, München",
                "Museum Lehn, Türkenstraße 9, München",
                "Neue Galerie, , München",
            ]
        );
    }

    #[test]
    fn names_in_capitals() {
        assert_eq!(calm("K20"), "K20");
        assert_eq!(calm("LWL-MUSEUM FÜR KUNST"), "LWL-Museum für Kunst");
        assert_eq!(calm("MMK"), "MMK");
        assert_eq!(calm("Haus K21"), "Haus K21");
        let office = "STAATLICHE SAMMLUNGEN (Verwaltung)\nRingstr. 1\n80333 München";
        assert!(labelled(office).is_empty());
    }
}
