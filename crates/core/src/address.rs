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
    let lines: Vec<&str> = text
        .lines()
        .flat_map(|l| l.split(['|', '•', '·']))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut out: Vec<Address> = Vec::new();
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
            let above = || i.checked_sub(1).map(|i| lines[i].to_owned());
            let street = match street(&before) {
                Some(s) => Some(s),
                None if before.is_empty() => above().and_then(|l| street(&l)),
                None => None,
            };
            if let Some(street) = street {
                let found = Address {
                    street,
                    postcode: postcode.to_owned(),
                    city,
                };
                if !out.contains(&found) {
                    out.push(found);
                }
            }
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
}
