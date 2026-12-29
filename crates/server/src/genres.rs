//! What kind of music or art it is, if the text of an event says so in plain words. Works without
//! a language model and only shows what is printed there, so nothing is guessed or stored.

use happenings_core::SchemaType;

/// The most that are shown.
const MOST: usize = 4;

/// How a word begins in a text, and what we call it. Words with a second meaning (House, Rock,
/// Pop, Metal) are left out: a missing genre is better than a wrong one.
type Words = &'static [(&'static str, &'static str)];

const MUSIC: Words = &[
    ("Techno", "Techno"),
    ("Deep House", "Deep House"),
    ("House-Musik", "House"),
    ("Drum and Bass", "Drum and Bass"),
    ("Drum & Bass", "Drum and Bass"),
    ("Dubstep", "Dubstep"),
    ("Ambient", "Ambient"),
    ("Elektronische Musik", "Elektronisch"),
    ("Jazz", "Jazz"),
    ("Blues", "Blues"),
    ("Hip-Hop", "Hip-Hop"),
    ("HipHop", "Hip-Hop"),
    ("Hip Hop", "Hip-Hop"),
    ("Reggae", "Reggae"),
    ("Punk", "Punk"),
    ("Hardcore", "Hardcore"),
    ("Indie-Rock", "Indie-Rock"),
    ("Indie-Pop", "Indie-Pop"),
    ("Indie-Folk", "Indie-Folk"),
    ("Post-Rock", "Post-Rock"),
    ("Post-Punk", "Post-Punk"),
    ("Krautrock", "Krautrock"),
    ("Singer-Songwriter", "Singer-Songwriter"),
    ("Liedermacher", "Liedermacher"),
    ("Chanson", "Chanson"),
    ("Schlager", "Schlager"),
    ("Kammermusik", "Kammermusik"),
    ("Sinfonie", "Klassik"),
    ("Symphonie", "Klassik"),
    ("Klassische Musik", "Klassik"),
    ("Neue Musik", "Neue Musik"),
    ("Improvisierte Musik", "Improvisation"),
    ("Tango", "Tango"),
    ("Salsa", "Salsa"),
    ("Klezmer", "Klezmer"),
];

const ART: Words = &[
    ("Malerei", "Malerei"),
    ("Gemälde", "Malerei"),
    ("Aquarell", "Aquarell"),
    ("Fotografie", "Fotografie"),
    ("Street Photography", "Street Photography"),
    ("Streetfotografie", "Street Photography"),
    ("Straßenfotografie", "Street Photography"),
    ("Dokumentarfotografie", "Dokumentarfotografie"),
    ("Porträtfotografie", "Porträtfotografie"),
    ("Landschaftsfotografie", "Landschaftsfotografie"),
    ("Architekturfotografie", "Architekturfotografie"),
    ("Modefotografie", "Modefotografie"),
    ("Photographie", "Fotografie"),
    ("Skulptur", "Skulptur"),
    ("Bildhauer", "Skulptur"),
    ("Zeichnung", "Zeichnung"),
    ("Druckgrafik", "Druckgrafik"),
    ("Holzschnitt", "Holzschnitt"),
    ("Lithografie", "Lithografie"),
    ("Collage", "Collage"),
    ("Installation", "Installation"),
    ("Medieninstallation", "Medieninstallation"),
    ("Videoinstallation", "Videokunst"),
    ("Lichtinstallation", "Lichtkunst"),
    ("Lichtkunst", "Lichtkunst"),
    ("Klanginstallation", "Klangkunst"),
    ("Klangkunst", "Klangkunst"),
    ("Videokunst", "Videokunst"),
    ("Medienkunst", "Medienkunst"),
    ("Performance", "Performance"),
    ("Keramik", "Keramik"),
    ("Textilkunst", "Textilkunst"),
    ("Street-Art", "Street-Art"),
    ("Street Art", "Street-Art"),
    ("Pop-Art", "Pop-Art"),
    ("Pop Art", "Pop-Art"),
    ("Radierung", "Radierung"),
    ("Barockmalerei", "Barockkunst"),
    ("Jugendstil", "Jugendstil"),
    ("Kubist", "Kubismus"),
    ("Kubismus", "Kubismus"),
    ("Dadaist", "Dada"),
    ("Dadaismus", "Dada"),
    ("Neue Sachlichkeit", "Neue Sachlichkeit"),
    ("Neuen Sachlichkeit", "Neue Sachlichkeit"),
    ("Klassische Moderne", "Klassische Moderne"),
    ("Klassischen Moderne", "Klassische Moderne"),
    ("Zeitgenössische Kunst", "Zeitgenössische Kunst"),
    ("Zeitgenössischer Kunst", "Zeitgenössische Kunst"),
    ("Gegenwartskunst", "Zeitgenössische Kunst"),
    ("Abstrakte Kunst", "Abstrakte Kunst"),
    ("Abstrakte Malerei", "Abstrakte Kunst"),
    ("Op-Art", "Op-Art"),
    ("Minimal Art", "Minimal Art"),
    ("Fluxus", "Fluxus"),
    ("Land Art", "Land Art"),
    ("Expressionist", "Expressionismus"),
    ("Expressionismus", "Expressionismus"),
    ("Impressionist", "Impressionismus"),
    ("Impressionismus", "Impressionismus"),
    ("Surrealist", "Surrealismus"),
    ("Surrealismus", "Surrealismus"),
    ("Konzeptkunst", "Konzeptkunst"),
    ("Architektur", "Architektur"),
];

const STAGE: Words = &[
    ("Kabarett", "Kabarett"),
    ("Comedy", "Comedy"),
    ("Improtheater", "Improtheater"),
    ("Impro-Theater", "Improtheater"),
    ("Tanztheater", "Tanztheater"),
    ("Ballett", "Ballett"),
    ("Figurentheater", "Figurentheater"),
    ("Puppentheater", "Figurentheater"),
    ("Musical", "Musical"),
    ("Operette", "Operette"),
    ("Oper", "Oper"),
    ("Komödie", "Komödie"),
    ("Tragödie", "Tragödie"),
    ("Poetry Slam", "Poetry Slam"),
    ("Poetry-Slam", "Poetry Slam"),
    ("Lyrik", "Lyrik"),
    ("Roman", "Roman"),
    ("Krimi", "Krimi"),
    ("Sachbuch", "Sachbuch"),
];

const FILM: Words = &[
    ("Dokumentarfilm", "Dokumentarfilm"),
    ("Kurzfilm", "Kurzfilm"),
    ("Stummfilm", "Stummfilm"),
    ("Animationsfilm", "Animationsfilm"),
    ("Spielfilm", "Spielfilm"),
    ("Komödie", "Komödie"),
    ("Thriller", "Thriller"),
    ("Science-Fiction", "Science-Fiction"),
];

/// Endings a word may have and still be the same: "Skulpturen", "expressionistische".
const ENDINGS: &[&str] = &[
    "", "s", "e", "n", "en", "er", "in", "innen", "isch", "ische", "ischen", "ischer", "abend",
    "film", "filme", "konzert", "club",
];

/// In the order in which the text names them.
pub fn printed(kind: SchemaType, text: &str) -> Vec<String> {
    let words = match kind {
        SchemaType::MusicEvent | SchemaType::DanceEvent | SchemaType::Festival => MUSIC,
        SchemaType::ExhibitionEvent => ART,
        SchemaType::TheaterEvent | SchemaType::ComedyEvent | SchemaType::LiteraryEvent => STAGE,
        SchemaType::ScreeningEvent => FILM,
        _ => return Vec::new(),
    };
    let text = text.to_lowercase();
    let mut found: Vec<(usize, &str)> = Vec::new();
    for (start, name) in words {
        let start = start.to_lowercase();
        let at = text.match_indices(&start).find(|(i, _)| {
            let before = text[..*i].chars().next_back();
            let rest = &text[i + start.len()..];
            let end = rest.find(|c: char| !c.is_alphanumeric());
            // "Post-Punk" is not Punk.
            before.is_none_or(|c| !c.is_alphanumeric() && c != '-')
                && ENDINGS.contains(&&rest[..end.unwrap_or(rest.len())])
        });
        if let Some((i, _)) = at.filter(|_| !found.iter().any(|f| f.1 == *name)) {
            found.push((i, name));
        }
    }
    found.sort();
    let names = found.into_iter().map(|f| f.1.to_owned());
    names.take(MOST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_text_says() {
        let art = |t| printed(SchemaType::ExhibitionEvent, t);
        assert_eq!(art("Tony Cragg: Skulpturen"), ["Skulptur"]);
        assert_eq!(
            art("Expressionistische Gemälde und Malerei, dazu Fotografien"),
            ["Expressionismus", "Malerei", "Fotografie"]
        );
        assert!(art("Stadt aus Licht. Eine Romanze in Jazz").is_empty());
        assert_eq!(
            art("Impressionisten, eine Medieninstallation und Street Photography"),
            [
                "Impressionismus",
                "Medieninstallation",
                "Street Photography"
            ]
        );
        let music = |t| printed(SchemaType::MusicEvent, t);
        assert_eq!(music("Jazzclub: Post-Punk aus Köln"), ["Jazz", "Post-Punk"]);
        assert!(music("Im Punkt an der Hausecke, mit Rock und Hemd").is_empty());
        let stage = |t| printed(SchemaType::TheaterEvent, t);
        assert!(stage("Die Operation am Romanplatz, romantisch").is_empty());
    }
}
