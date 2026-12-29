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
    // Art has two sides: how it is made, and which style or time it belongs to. An exhibition
    // may have one of each.
    ("Malerei", "", &["gemälde", "painting", "ölmalerei"]),
    ("Aquarell", "Malerei", &["aquarellmalerei", "watercolour"]),
    ("Zeichnung", "", &["drawing", "zeichnungen"]),
    ("Illustration", "Zeichnung", &["illustrationen"]),
    ("Comic", "Zeichnung", &["comics", "graphic novel", "manga"]),
    ("Fotografie", "", &["photographie", "photography", "foto"]),
    (
        "Street Photography",
        "Fotografie",
        &["streetfotografie", "street-fotografie", "straßenfotografie"],
    ),
    (
        "Dokumentarfotografie",
        "Fotografie",
        &[
            "documentary photography",
            "fotojournalismus",
            "reportagefotografie",
        ],
    ),
    (
        "Porträtfotografie",
        "Fotografie",
        &["portraitfotografie", "portrait photography"],
    ),
    (
        "Landschaftsfotografie",
        "Fotografie",
        &["landscape photography", "naturfotografie"],
    ),
    ("Architekturfotografie", "Fotografie", &[]),
    ("Modefotografie", "Fotografie", &["fashion photography"]),
    (
        "Skulptur",
        "",
        &["skulpturen", "sculpture", "bildhauerei", "plastik"],
    ),
    ("Keramik", "Skulptur", &["ceramics", "porzellan"]),
    ("Glaskunst", "Skulptur", &[]),
    (
        "Druckgrafik",
        "",
        &["druckgraphik", "grafik", "siebdruck", "printmaking"],
    ),
    ("Holzschnitt", "Druckgrafik", &[]),
    ("Lithografie", "Druckgrafik", &["lithographie"]),
    ("Radierung", "Druckgrafik", &["radierungen", "kupferstich"]),
    ("Plakatkunst", "Druckgrafik", &[]),
    ("Collage", "", &["collagen", "assemblage"]),
    (
        "Installation",
        "",
        &[
            "installationen",
            "installationskunst",
            "rauminstallation",
            "installation art",
        ],
    ),
    (
        "Lichtkunst",
        "Installation",
        &["lichtinstallation", "light art"],
    ),
    (
        "Klangkunst",
        "Installation",
        &["klanginstallation", "sound art"],
    ),
    (
        "Medienkunst",
        "",
        &[
            "neue medien",
            "digitale kunst",
            "digital art",
            "new media art",
        ],
    ),
    (
        "Medieninstallation",
        "Medienkunst",
        &["multimedia-installation", "interaktive installation"],
    ),
    (
        "Videokunst",
        "Medienkunst",
        &["video art", "videoinstallation"],
    ),
    ("Performance", "", &["performancekunst", "performance art"]),
    ("Textilkunst", "", &["textile art"]),
    ("Architektur", "", &["architecture"]),
    ("Design", "", &["produktdesign", "grafikdesign"]),
    ("Alte Meister", "", &["old masters"]),
    ("Renaissance", "Alte Meister", &[]),
    ("Barockkunst", "Alte Meister", &["barockmalerei"]),
    ("Kunst des 19. Jahrhunderts", "", &[]),
    ("Romantische Malerei", "Kunst des 19. Jahrhunderts", &[]),
    (
        "Impressionismus",
        "Kunst des 19. Jahrhunderts",
        &[
            "impressionism",
            "impressionisten",
            "postimpressionismus",
            "spätimpressionismus",
        ],
    ),
    (
        "Klassische Moderne",
        "",
        &["moderne kunst", "modern art", "moderne"],
    ),
    ("Jugendstil", "Klassische Moderne", &["art nouveau"]),
    (
        "Expressionismus",
        "Klassische Moderne",
        &["expressionism", "expressionisten"],
    ),
    ("Kubismus", "Klassische Moderne", &["cubism"]),
    ("Dada", "Klassische Moderne", &["dadaismus"]),
    ("Surrealismus", "Klassische Moderne", &["surrealism"]),
    ("Neue Sachlichkeit", "Klassische Moderne", &[]),
    ("Bauhaus", "Klassische Moderne", &[]),
    (
        "Zeitgenössische Kunst",
        "",
        &["gegenwartskunst", "contemporary art", "kunst der gegenwart"],
    ),
    (
        "Abstrakte Kunst",
        "",
        &["abstrakte malerei", "abstraktion", "abstract art"],
    ),
    ("Pop-Art", "Zeitgenössische Kunst", &[]),
    ("Op-Art", "Zeitgenössische Kunst", &[]),
    ("Minimal Art", "Zeitgenössische Kunst", &["minimalismus"]),
    ("Konzeptkunst", "Zeitgenössische Kunst", &["conceptual art"]),
    ("Fluxus", "Zeitgenössische Kunst", &[]),
    ("Land Art", "Zeitgenössische Kunst", &["landart"]),
    (
        "Street-Art",
        "Zeitgenössische Kunst",
        &["graffiti", "urban art"],
    ),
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

/// Could an event of this kind have this genre? A sculptor who gives a concert does not make it
/// sculpture, and a band at a reading does not make that punk.
pub fn suits(name: &str, kind: SchemaType) -> bool {
    use SchemaType::*;
    let name = known(name).unwrap_or(name);
    let top = above(name).last().copied().unwrap_or(name);
    let theirs: &[SchemaType] = match top {
        "Performance" => &[ExhibitionEvent, TheaterEvent, Festival],
        "Malerei"
        | "Zeichnung"
        | "Fotografie"
        | "Skulptur"
        | "Druckgrafik"
        | "Collage"
        | "Installation"
        | "Medienkunst"
        | "Textilkunst"
        | "Architektur"
        | "Design"
        | "Alte Meister"
        | "Kunst des 19. Jahrhunderts"
        | "Klassische Moderne"
        | "Zeitgenössische Kunst"
        | "Abstrakte Kunst" => &[ExhibitionEvent],
        "Musiktheater" => &[TheaterEvent, MusicEvent, Festival],
        "Kabarett" | "Comedy" | "Tanztheater" | "Figurentheater" | "Poetry Slam" => {
            &[TheaterEvent, ComedyEvent, LiteraryEvent, Festival]
        }
        "Dokumentarfilm" => &[ScreeningEvent],
        _ => &[MusicEvent, DanceEvent, Festival],
    };
    kind == Event || theirs.contains(&kind)
}

/// The same word means something else in a museum than in a club.
pub fn at(name: &str, kind: SchemaType) -> &str {
    match (kind, key(name).as_str()) {
        (SchemaType::ExhibitionEvent, "barock") => "Barockkunst",
        (SchemaType::ExhibitionEvent, "minimal") => "Minimal Art",
        _ => name,
    }
}

/// One evening, for what is usual somewhere.
#[derive(Debug, Clone, Default)]
pub struct Heard {
    pub title: String,
    pub genres: Vec<String>,
    /// Named by the evening itself, not passed on from the people on stage.
    pub own: bool,
    pub days_ago: f64,
}

/// What is usual at a venue.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usual {
    /// Genre and its part of the whole, the most common first.
    pub genres: Vec<(String, f64)>,
    /// So many evenings had a genre.
    pub evenings: usize,
}

/// Fewer evenings say nothing about a venue.
const SOME: usize = 3;
/// After so many days an evening counts half.
const HALF_LIFE: f64 = 540.0;
/// A genre passed on from the people on stage counts less than one that is printed.
const PASSED_ON: f64 = 0.7;
/// Smaller parts are counted as what they belong to.
const PART: f64 = 0.1;
/// And what is still smaller is not worth a word.
const TRACE: f64 = 0.05;
const MOST: usize = 5;

/// What a venue is known for, worked out from all its evenings. Every new one, and every artist
/// we learn something about, makes it better.
pub fn usual(all: &[Heard]) -> Usual {
    let all: Vec<&Heard> = all.iter().filter(|h| !h.genres.is_empty()).collect();
    if all.len() < SOME {
        return Usual::default();
    }
    // Thirty evenings of one musical do not make an opera house.
    let mut runs: HashMap<String, f64> = HashMap::new();
    for h in &all {
        *runs.entry(plain(&h.title)).or_default() += 1.0;
    }
    let mut parts: HashMap<String, (String, f64)> = HashMap::new();
    for h in &all {
        let fresh = 0.5_f64.powf(h.days_ago.max(0.0) / HALF_LIFE);
        let sure = if h.own { 1.0 } else { PASSED_ON };
        let much = fresh * sure / runs[&plain(&h.title)].sqrt() / h.genres.len() as f64;
        for g in &h.genres {
            let name = known(g).unwrap_or(g);
            let part = parts
                .entry(key(g))
                .or_insert_with(|| (name.to_owned(), 0.0));
            part.1 += much;
        }
    }
    let whole: f64 = parts.values().map(|p| p.1).sum();
    parts.values_mut().for_each(|p| p.1 /= whole);
    // Small parts go up the tree, the deepest first.
    for step in (1..5).rev() {
        let names: Vec<String> = parts.values().map(|p| p.0.clone()).collect();
        for name in names.iter().filter(|n| above(n).len() == step) {
            pass_up(&mut parts, name);
        }
    }
    let mut genres: Vec<(String, f64)> = parts.into_values().filter(|p| p.1 >= TRACE).collect();
    genres.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    genres.truncate(MOST);
    Usual {
        genres,
        evenings: all.len(),
    }
}

fn pass_up(parts: &mut HashMap<String, (String, f64)>, name: &str) {
    let small = parts.get(&key(name)).is_some_and(|p| p.1 < PART);
    let (true, Some(up)) = (small, above(name).first().copied()) else {
        return;
    };
    if let Some((_, much)) = parts.remove(&key(name)) {
        let there = parts.entry(key(up)).or_insert_with(|| (up.to_owned(), 0.0));
        there.1 += much;
    }
}

/// What most of these lists agree on, one list per evening or per person, the most common first
/// and at most `most`. In the names we show.
pub fn together(lists: &[Vec<String>], half: bool, most: usize) -> Vec<String> {
    let mut counted: Vec<(String, String, usize)> = Vec::new();
    for list in lists {
        let mut seen = Vec::new();
        for g in list {
            let key = key(g);
            if key.is_empty() || seen.contains(&key) {
                continue;
            }
            match counted.iter_mut().find(|c| c.0 == key) {
                Some(c) => c.2 += 1,
                None => counted.push((key.clone(), known(g).unwrap_or(g).to_owned(), 1)),
            }
            seen.push(key);
        }
    }
    if half {
        counted.retain(|c| c.2 * 2 >= lists.len());
    }
    // Stays in order where it is even: whoever is named first is the main act.
    counted.sort_by_key(|c| std::cmp::Reverse(c.2));
    counted.into_iter().take(most).map(|c| c.1).collect()
}

/// All names in the tree, for whoever has to choose.
pub fn names() -> impl Iterator<Item = &'static str> {
    TREE.iter().map(|e| e.0)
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

    fn heard(title: &str, genres: &[&str], own: bool, days_ago: f64) -> Heard {
        Heard {
            title: title.into(),
            genres: genres.iter().map(|g| g.to_string()).collect(),
            own,
            days_ago,
        }
    }

    fn part(u: &Usual, name: &str) -> f64 {
        u.genres.iter().find(|g| g.0 == name).map_or(0.0, |g| g.1)
    }

    #[test]
    fn a_venue_becomes_known_for_something() {
        let two = [
            heard("A", &["techno"], true, 0.0),
            heard("B", &["Techno"], true, 0.0),
        ];
        assert_eq!(usual(&two), Usual::default(), "too early to say");

        let mut all = two.to_vec();
        all.push(heard("C", &["House"], false, 0.0));
        all.push(heard("D", &[], true, 0.0));
        let u = usual(&all);
        assert_eq!((u.evenings, u.genres[0].0.as_str()), (3, "Techno"));
        assert!(part(&u, "House") < 0.3, "passed on counts less: {u:?}");

        // Old evenings fade, and a long run counts as few.
        let mut all: Vec<Heard> = (0..5)
            .map(|n| heard(&n.to_string(), &["Jazz"], true, 1000.0))
            .collect();
        all.extend((0..5).map(|n| heard(&format!("n{n}"), &["Punk"], true, 0.0)));
        assert!(part(&usual(&all), "Punk") > 0.7);
        let mut all: Vec<Heard> = (0..25)
            .map(|_| heard("Cats", &["Musical"], true, 0.0))
            .collect();
        all.extend((0..10).map(|n| heard(&n.to_string(), &["Oper"], true, 0.0)));
        assert_eq!(usual(&all).genres[0].0, "Oper");
    }

    #[test]
    fn small_parts_are_told_as_the_whole() {
        let many = [
            "Dub Techno",
            "Acid Techno",
            "Deep House",
            "Tech House",
            "Trance",
        ];
        let mut all: Vec<Heard> = many.iter().map(|g| heard(g, &[g], true, 0.0)).collect();
        all.extend((0..60).map(|n| heard(&n.to_string(), &["Jazz"], true, 0.0)));
        let u = usual(&all);
        assert_eq!(u.genres.len(), 2, "{u:?}");
        assert!(
            (part(&u, "Elektronisch") - 5.0 / 65.0).abs() < 1e-6,
            "{u:?}"
        );
    }

    #[test]
    fn what_several_agree_on_comes_first() {
        let lists = [vec!["electronic", "Jazz"], vec!["Punk", "jazz"]];
        let lists = lists.map(|l| l.into_iter().map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(together(&lists, false, 2), ["Jazz", "Elektronisch"]);
        let three = [lists[0].clone(), lists[1].clone(), lists[1].clone()];
        assert_eq!(together(&three, true, 4), ["Jazz", "Punk"]);
    }

    #[test]
    fn a_genre_has_to_suit_the_evening() {
        use SchemaType::*;
        assert!(suits("Dub Techno", DanceEvent) && suits("Gamelan", MusicEvent));
        for g in ["Impressionismus", "Medieninstallation", "Streetfotografie"] {
            assert!(suits(g, ExhibitionEvent) && !suits(g, MusicEvent), "{g}");
        }
        assert!(suits(at("Barock", ExhibitionEvent), ExhibitionEvent));
        assert_eq!(at("Barock", MusicEvent), "Barock");
        assert!(!suits("Keramik", MusicEvent) && suits("Keramik", ExhibitionEvent));
        assert!(!suits("Punk", LiteraryEvent) && suits("Punk", Event));
        assert!(suits("Oper", TheaterEvent) && !suits("Oper", ScreeningEvent));
    }

    #[test]
    fn parts_belong_to_the_whole_and_not_the_other_way_round() {
        assert_eq!(above("dub techno"), ["Techno", "Elektronisch"]);
        assert!(within("Dub Techno", "electronic") && within("Techno", "techno"));
        assert!(!within("Elektronisch", "Techno") && !within("Dub Techno", "House"));
        assert!(above("Gamelan").is_empty() && within("Gamelan", "gamelan"));
    }
}
