//! Writes sample pictures: `cargo run -p happenings-poster --example look -- /tmp`

use happenings_poster::{png, Format, Poster};

fn main() {
    let to = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let samples = [
        (
            "Hinterhof-Session",
            "Hof 12",
            Some(("#ff9fc6", Some("#7a0019"), Some("narrow"))),
        ),
        (
            "Tanzen im Keller",
            "Kellerclub",
            Some(("#0c0c0c", Some("#b6ff9c"), Some("mono"))),
        ),
        (
            "Was wäre, wenn das Tal autofrei wäre? Ein Abend mit Karten",
            "Buchladen Ölberg",
            None,
        ),
        (
            "Der letzte Webstuhl",
            "Kino im Hof",
            Some(("#7d1128", Some("#ffd9e4"), Some("serif"))),
        ),
    ];
    for (i, (title, venue, look)) in samples.into_iter().enumerate() {
        let mut p = Poster {
            title: title.into(),
            venue: venue.into(),
            city: "Wuppertal".into(),
            kind: "Konzert".into(),
            date: "Sa 26.12.".into(),
            time: "20:00".into(),
            price: "12 €".into(),
            ..Poster::default()
        };
        p.dress(look, Some(happenings_core::Stock::Watch));
        for (name, format) in [("wide", Format::Wide), ("story", Format::Story)] {
            if let Some(bytes) = png(&p, format) {
                std::fs::write(format!("{to}/{name}-{i}.png"), bytes).expect("writable folder");
            }
        }
    }
}
