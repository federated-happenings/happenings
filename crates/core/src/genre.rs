//! Which music, art or stage belongs together: techno is electronic music, hard bop is jazz.
//!
//! A small tree written by hand (ADR 0042), with the German names we show and the words that
//! websites and MusicBrainz use. What is not in it stays what it is, a genre of its own.

use crate::SchemaType;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Name, the genre it belongs to (empty: none), other words for it.
type Entry = (&'static str, &'static str, &'static [&'static str]);

const TREE: &[Entry] = &[
    (
        "Elektronisch",
        "",
        &[
            "electronic",
            "electronica",
            "elektronik",
            "elektronische Musik",
            "electronic music",
            "edm",
        ],
    ),
    ("Techno", "Elektronisch", &["techno music"]),
    ("Dub Techno", "Techno", &[]),
    ("Acid Techno", "Techno", &["acid"]),
    ("Hard Techno", "Techno", &["hardtechno", "schranz"]),
    ("Minimal", "Techno", &["minimal techno"]),
    ("House", "Elektronisch", &["house music", "house-musik"]),
    ("Deep House", "House", &[]),
    ("Tech House", "House", &[]),
    ("Acid House", "House", &[]),
    ("Progressive House", "House", &[]),
    (
        "Trance",
        "Elektronisch",
        &["psytrance", "goa", "goa trance", "psychedelic trance"],
    ),
    (
        "Drum and Bass",
        "Elektronisch",
        &["drum & bass", "drum'n'bass", "drum n bass", "dnb", "d&b"],
    ),
    ("Jungle", "Drum and Bass", &[]),
    ("Dubstep", "Elektronisch", &[]),
    ("Breakbeat", "Elektronisch", &["breaks", "breakcore"]),
    ("Electro", "Elektronisch", &["elektro"]),
    ("Ambient", "Elektronisch", &["dark ambient", "drone"]),
    ("IDM", "Elektronisch", &["intelligent dance music"]),
    ("Synthpop", "Elektronisch", &["synth-pop", "electropop"]),
    (
        "Downtempo",
        "Elektronisch",
        &["trip hop", "trip-hop", "chillout"],
    ),
    ("UK Garage", "Elektronisch", &["2-step"]),
    (
        "Disco",
        "",
        &["nu disco", "nu-disco", "italo disco", "italo-disco"],
    ),
    ("Jazz", "", &["jazzmusik"]),
    ("Free Jazz", "Jazz", &["avant-garde jazz"]),
    ("Bebop", "Jazz", &["hard bop", "post-bop", "bop"]),
    ("Swing", "Jazz", &["big band", "bigband"]),
    ("Fusion", "Jazz", &["jazz fusion", "jazz-rock", "jazzrock"]),
    (
        "Nu Jazz",
        "Jazz",
        &["acid jazz", "contemporary jazz", "modern jazz"],
    ),
    (
        "Improvisation",
        "",
        &[
            "improvisierte Musik",
            "free improvisation",
            "freie improvisation",
        ],
    ),
    ("Blues", "", &["bluesrock", "blues rock"]),
    (
        "Hip-Hop",
        "",
        &[
            "hip hop",
            "hiphop",
            "rap",
            "deutschrap",
            "german hip hop",
            "conscious hip hop",
        ],
    ),
    ("Trap", "Hip-Hop", &[]),
    ("Soul", "", &["neo soul", "neo-soul"]),
    ("Funk", "", &[]),
    ("R&B", "", &["rnb", "contemporary r&b", "rhythm and blues"]),
    ("Reggae", "", &["roots reggae"]),
    ("Dancehall", "Reggae", &[]),
    ("Dub", "Reggae", &[]),
    ("Ska", "", &["ska punk", "ska-punk"]),
    ("Rock", "", &["rockmusik", "rock music", "classic rock"]),
    (
        "Indie-Rock",
        "Rock",
        &["indie", "indierock", "alternative rock", "alternative"],
    ),
    ("Post-Rock", "Rock", &["math rock"]),
    ("Krautrock", "Rock", &[]),
    (
        "Psychedelic Rock",
        "Rock",
        &["psychedelic", "psychrock", "neo-psychedelia"],
    ),
    ("Stoner Rock", "Rock", &["stoner", "doom rock"]),
    ("Shoegaze", "Rock", &["dream pop", "dreampop"]),
    ("Garage Rock", "Rock", &["garage"]),
    ("Noise Rock", "Rock", &[]),
    ("Punk", "Rock", &["punk rock", "punkrock", "deutschpunk"]),
    ("Hardcore", "Punk", &["hardcore punk"]),
    ("Post-Hardcore", "Hardcore", &["emo", "screamo"]),
    ("Post-Punk", "Punk", &["postpunk"]),
    (
        "Wave",
        "",
        &[
            "new wave",
            "darkwave",
            "dark wave",
            "cold wave",
            "coldwave",
            "neue deutsche welle",
            "ndw",
            "gothic",
            "goth",
        ],
    ),
    ("Metal", "", &["heavy metal"]),
    ("Black Metal", "Metal", &[]),
    ("Death Metal", "Metal", &["melodic death metal"]),
    ("Doom Metal", "Metal", &["doom", "sludge", "sludge metal"]),
    ("Thrash Metal", "Metal", &["thrash"]),
    ("Metalcore", "Metal", &["deathcore"]),
    ("Pop", "", &["popmusik", "pop music", "deutschpop"]),
    ("Indie-Pop", "Pop", &["indiepop", "bedroom pop"]),
    ("Schlager", "Pop", &[]),
    ("Folk", "", &["folkmusik", "contemporary folk"]),
    ("Indie-Folk", "Folk", &["indiefolk", "folk rock"]),
    (
        "Singer-Songwriter",
        "Folk",
        &["songwriter", "singer/songwriter"],
    ),
    ("Liedermacher", "Singer-Songwriter", &["liedermacherin"]),
    ("Country", "Folk", &["americana", "bluegrass"]),
    ("Chanson", "", &[]),
    (
        "Klassik",
        "",
        &["klassische Musik", "classical", "classical music"],
    ),
    (
        "Kammermusik",
        "Klassik",
        &["chamber music", "streichquartett"],
    ),
    (
        "Barock",
        "Klassik",
        &["baroque", "alte musik", "early music"],
    ),
    ("Chormusik", "Klassik", &["choral", "chor"]),
    (
        "Neue Musik",
        "Klassik",
        &["contemporary classical", "modern classical"],
    ),
    (
        "Experimentell",
        "",
        &[
            "experimental",
            "avantgarde",
            "avant-garde",
            "experimentelle Musik",
        ],
    ),
    ("Noise", "Experimentell", &["harsh noise"]),
    ("Weltmusik", "", &["world music"]),
    ("Afrobeat", "Weltmusik", &["afrobeats", "afro"]),
    ("Klezmer", "Weltmusik", &[]),
    ("Balkan", "Weltmusik", &["balkan beats", "balkan brass"]),
    ("Latin", "Weltmusik", &["latin music", "latino"]),
    ("Tango", "Latin", &[]),
    ("Salsa", "Latin", &[]),
    ("Cumbia", "Latin", &[]),
    ("Bossa Nova", "Latin", &["samba"]),
    ("Malerei", "", &["gemälde", "painting"]),
    ("Aquarell", "Malerei", &[]),
    ("Zeichnung", "", &["drawing", "zeichnungen"]),
    ("Fotografie", "", &["photographie", "photography", "foto"]),
    (
        "Skulptur",
        "",
        &["skulpturen", "sculpture", "bildhauerei", "plastik"],
    ),
    ("Keramik", "Skulptur", &["ceramics"]),
    ("Druckgrafik", "", &["druckgraphik", "grafik", "siebdruck"]),
    ("Holzschnitt", "Druckgrafik", &[]),
    ("Lithografie", "Druckgrafik", &[]),
    (
        "Medienkunst",
        "",
        &["neue medien", "digitale kunst", "digital art"],
    ),
    ("Videokunst", "Medienkunst", &["video art"]),
    ("Kabarett", "", &["musikkabarett"]),
    ("Comedy", "", &["stand-up", "stand-up comedy", "standup"]),
    ("Improtheater", "Comedy", &["impro", "theatersport"]),
    (
        "Tanztheater",
        "",
        &["zeitgenössischer Tanz", "modern dance"],
    ),
    ("Ballett", "Tanztheater", &[]),
    ("Musiktheater", "", &[]),
    ("Oper", "Musiktheater", &["opera"]),
    ("Operette", "Musiktheater", &[]),
    ("Musical", "Musiktheater", &[]),
    ("Figurentheater", "", &["puppentheater"]),
    ("Poetry Slam", "", &["slam", "spoken word"]),
    ("Dokumentarfilm", "", &["doku", "documentary"]),
];

/// Letters only, so that "Hip-Hop", "hip hop" and "HipHop" are one.
fn plain(name: &str) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric()).take(40);
    letters.flat_map(char::to_lowercase).collect()
}

fn index() -> &'static HashMap<String, &'static Entry> {
    static INDEX: OnceLock<HashMap<String, &'static Entry>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let words = TREE.iter().flat_map(|e| {
            let all = std::iter::once(&e.0).chain(e.2);
            all.map(move |w| (plain(w), e))
        });
        words.collect()
    })
}

/// The name we have for it. `None`: not in the tree.
pub fn known(name: &str) -> Option<&'static str> {
    index().get(&plain(name)).map(|e| e.0)
}

/// The same for whatever is written the same way or means the same.
pub fn key(name: &str) -> String {
    plain(known(name).unwrap_or(name))
}

/// What it belongs to, the closest first: "Dub Techno" gives techno, then electronic music.
pub fn above(name: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    let mut at = index().get(&plain(name));
    while let Some(up) = at.and_then(|e| index().get(&plain(e.1))) {
        out.push(up.0);
        at = Some(up);
    }
    out
}

/// Some say "Comedy" for what it sounds like, others for what kind of evening it is. That is one
/// thing and not two.
pub fn kind(name: &str) -> Option<SchemaType> {
    Some(match key(name).as_str() {
        "konzert" => SchemaType::MusicEvent,
        "party" => SchemaType::DanceEvent,
        "festival" => SchemaType::Festival,
        "theater" => SchemaType::TheaterEvent,
        "comedy" => SchemaType::ComedyEvent,
        "lesung" => SchemaType::LiteraryEvent,
        "film" => SchemaType::ScreeningEvent,
        "ausstellung" => SchemaType::ExhibitionEvent,
        "workshop" => SchemaType::EducationEvent,
        _ => return None,
    })
}

/// Is `name` this genre, or a part of it?
pub fn within(name: &str, genre: &str) -> bool {
    let wanted = key(genre);
    key(name) == wanted || above(name).iter().any(|up| plain(up) == wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_holds_together() {
        let mut words = HashMap::new();
        for e in TREE {
            assert!(e.1.is_empty() || TREE.iter().any(|p| p.0 == e.1), "{}", e.0);
            assert!(above(e.0).len() < 5, "{}", e.0);
            for w in std::iter::once(&e.0).chain(e.2) {
                let before = words.insert(plain(w), e.0);
                assert!(
                    before.is_none_or(|b| b == e.0),
                    "{w}: {before:?} and {}",
                    e.0
                );
            }
        }
    }

    #[test]
    fn other_words_mean_the_same() {
        assert_eq!(known("hip hop"), Some("Hip-Hop"));
        assert_eq!(key("electronic"), key("Elektronische Musik"));
        assert_eq!(known("Gamelan"), None);
        assert_eq!(key("Gamelan"), "gamelan");
    }

    #[test]
    fn parts_belong_to_the_whole_and_not_the_other_way_round() {
        assert_eq!(above("dub techno"), ["Techno", "Elektronisch"]);
        assert!(within("Dub Techno", "electronic") && within("Techno", "techno"));
        assert!(!within("Elektronisch", "Techno") && !within("Dub Techno", "House"));
        assert!(above("Gamelan").is_empty() && within("Gamelan", "gamelan"));
    }
}
