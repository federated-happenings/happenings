//! Finds a postal address in the text of a page, such as the imprint of a venue.
//!
//! Looks for a postcode with a city behind it and a street with a number before it, the way
//! addresses are printed in Germany, Austria and Switzerland.

#[derive(Debug, Clone, PartialEq, Eq)]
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
const NO_NAME: [&str; 32] = [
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
];

/// Addresses with the name printed with them, for websites of several houses. One address is
/// kept once, with its first name.
pub fn labelled(text: &str) -> Vec<(String, Address)> {
    let mut out: Vec<(String, Address)> = Vec::new();
    for (label, found) in all(text) {
        let label = label.trim_matches(|c: char| !c.is_alphanumeric() && c != ')');
        let size = label.chars().count();
        let first = label.split(|c: char| !c.is_alphanumeric()).next();
        let first = first.unwrap_or_default().to_lowercase();
        let named = (2..=60).contains(&size)
            && label.chars().any(char::is_alphabetic)
            && !label.contains('@')
            && !NO_NAME.contains(&first.as_str());
        let same = |a: &Address| (&a.street, &a.postcode) == (&found.street, &found.postcode);
        if named && !out.iter().any(|(_, a)| same(a)) {
            out.push((label.to_owned(), found));
        }
    }
    out
}

/// Every address with what stands before it: the rest of its line, or the line above.
fn all(text: &str) -> Vec<(String, Address)> {
    let lines: Vec<&str> = text
        .lines()
        .flat_map(|l| l.split(['|', '•', '·']))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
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
                (None, Some(above)) if before.is_empty() => (above, lines[above].to_owned()),
                _ => (i, before),
            };
            let Some(street) = street(&line) else {
                continue;
            };
            let rest = line.rfind(&street).map_or("", |s| line[..s].trim());
            let label = match rest {
                "" => at.checked_sub(1).map_or("", |above| lines[above]),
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

/// The street at the end of a line: "Hof 12 e. V., Luisenstr. 12a," is "Luisenstr. 12a".
fn street(line: &str) -> Option<String> {
    let line = line.trim_end_matches(|c: char| !c.is_alphanumeric());
    let part = line.rsplit([',', ':', ';']).next()?.trim();
    let words: Vec<&str> = part.split_whitespace().collect();
    // The number is the last word, or the last but one: "12 a", "5 – 7".
    let number = words
        .iter()
        .rposition(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    let sure = |w: &&str| {
        let w = w.to_lowercase();
        let w = w.trim_end_matches('.');
        [
            "straße", "strasse", "str", "platz", "weg", "allee", "gasse", "ufer", "damm", "ring",
        ]
        .iter()
        .any(|e| w.ends_with(e))
    };
    let digits = words[number].bytes().take_while(u8::is_ascii_digit).count();
    if number == 0 || words.len() - number > 3 || digits > 3 || words[number].len() > 9 {
        return None;
    }
    // A name of the house may stand in front, without a comma.
    let from = words[..number]
        .iter()
        .rposition(sure)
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
}
