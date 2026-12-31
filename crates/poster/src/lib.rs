//! An event's poster as a picture: for link previews and for stories (ADR 0020).
//!
//! The same rules as on the wall (DESIGN.md): the guest's paper, ink and typeface, our order,
//! our date. Drawn as SVG and rendered here, so index and instance need no browser.

pub mod motif;
pub mod words;

use happenings_core::look::{self, Face};
use happenings_core::motif::Piece;
use happenings_core::Stock;
use resvg::{tiny_skia, usvg};
use std::fmt::Write;
use std::sync::{Arc, OnceLock};

/// What stands on the poster.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Poster {
    pub title: String,
    /// The people, if they lead (`happenings_core::billing`). The title is small then.
    pub names: Vec<String>,
    pub venue: String,
    pub city: String,
    pub kind: String,
    pub date: String,
    pub time: String,
    pub price: String,
    pub cancelled: bool,
    pub paper: String,
    pub ink: String,
    pub face: Face,
    /// Behind everything, may be empty.
    pub motif: Vec<Piece>,
    /// A second colour for the motif.
    pub accent: Option<String>,
}

impl Poster {
    /// The guest's colours, or the house poster of this kind of event.
    pub fn dress(
        &mut self,
        look: Option<(&str, Option<&str>, Option<&str>)>,
        stock: Option<Stock>,
    ) {
        match look.filter(|l| look::is_colour(l.0)) {
            Some((paper, ink, face)) => {
                self.paper = paper.to_owned();
                self.ink = look::readable_ink(paper, ink);
                self.face = face.and_then(|f| f.parse().ok()).unwrap_or_default();
            }
            None => {
                self.paper = match stock {
                    Some(Stock::Loud) => "#ffd43b",
                    Some(Stock::Watch) => "#9db8f2",
                    Some(Stock::Join) => "#3fb87a",
                    None => "#ffffff",
                }
                .into();
                self.ink = "#000000".into();
                self.face = Face::Narrow;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// 1200 × 630, for link previews.
    Wide,
    /// 1080 × 1920, for stories and status.
    Story,
}

impl Format {
    pub fn size(self) -> (u32, u32) {
        match self {
            Format::Wide => (1200, 630),
            Format::Story => (1080, 1920),
        }
    }
}

const NARROW: &[u8] = include_bytes!("../fonts/Bricolage-Narrow.ttf");
const FONTS: [&[u8]; 8] = [
    NARROW,
    include_bytes!("../fonts/Bricolage-Narrow-ext.ttf"),
    include_bytes!("../fonts/Bricolage-Text.ttf"),
    include_bytes!("../fonts/Bricolage-Text-ext.ttf"),
    include_bytes!("../fonts/Guest-Wide.ttf"),
    include_bytes!("../fonts/Guest-Serif.ttf"),
    include_bytes!("../fonts/Guest-Mono.ttf"),
    include_bytes!("../fonts/Guest-Round.ttf"),
];

/// Family name, font for measuring, line height.
fn voice(face: Face) -> (&'static str, &'static [u8], f32) {
    match face {
        Face::Narrow => ("HP Narrow", NARROW, 0.88),
        Face::Wide => ("HP Wide", FONTS[4], 0.98),
        Face::Serif => ("HP Serif", FONTS[5], 1.0),
        Face::Mono => ("HP Mono", FONTS[6], 1.02),
        Face::Round => ("HP Round", FONTS[7], 0.96),
    }
}

fn options() -> &'static usvg::Options<'static> {
    static ONCE: OnceLock<usvg::Options<'static>> = OnceLock::new();
    ONCE.get_or_init(|| {
        let mut o = usvg::Options::default();
        let db = Arc::make_mut(&mut o.fontdb);
        for f in FONTS {
            db.load_font_data(f.to_vec());
        }
        o.image_href_resolver.resolve_string = Box::new(|_, _| None);
        o
    })
}

/// Widths in units of the font size.
struct Ruler<'a>(ttf_parser::Face<'a>);

impl Ruler<'_> {
    fn new(font: &[u8]) -> Option<Ruler<'_>> {
        ttf_parser::Face::parse(font, 0).ok().map(Ruler)
    }

    fn width(&self, s: &str) -> f32 {
        let em = f32::from(self.0.units_per_em());
        s.chars()
            .map(|c| {
                let known = self.0.glyph_index(c);
                known
                    .and_then(|g| self.0.glyph_hor_advance(g))
                    .map_or(0.6, |a| f32::from(a) / em)
            })
            .sum()
    }

    /// Lines of at most `room` ems. `None` if one word alone is wider.
    fn wrap(&self, words: &[&str], room: f32) -> Option<Vec<String>> {
        let mut lines: Vec<String> = Vec::new();
        for w in words {
            if self.width(w) > room {
                return None;
            }
            match lines.last_mut() {
                // "Hinterhof-" and "Session" are one word that may break there.
                Some(l)
                    if l.ends_with('-')
                        && !l.ends_with(" -")
                        && *w != "-"
                        && self.width(l) + self.width(w) <= room =>
                {
                    l.push_str(w);
                }
                Some(l) if self.width(l) + self.width(" ") + self.width(w) <= room => {
                    l.push(' ');
                    l.push_str(w);
                }
                _ => lines.push((*w).to_owned()),
            }
        }
        Some(lines)
    }

    /// The largest size at which all parts fit, each on lines of its own, and the lines.
    fn fit(&self, parts: &[&str], w: f32, h: f32, leading: f32, max: f32) -> (f32, Vec<String>) {
        let parts: Vec<Vec<&str>> = parts
            .iter()
            .map(|p| {
                p.split_whitespace()
                    .flat_map(|w| w.split_inclusive('-'))
                    .collect()
            })
            .collect();
        let mut size = max;
        while size > 30.0 {
            let lines: Option<Vec<_>> = parts.iter().map(|p| self.wrap(p, w / size)).collect();
            if let Some(lines) = lines.map(|l| l.concat()) {
                if lines.len() as f32 * size * leading <= h {
                    return (size, lines);
                }
            }
            size *= 0.96;
        }
        // Very long: small, and cut where the room ends.
        let words: Vec<String> = parts
            .iter()
            .flatten()
            .map(|w| w.chars().take(30).collect::<String>())
            .collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let mut lines = self.wrap(&words, w / 30.0).unwrap_or_default();
        lines.truncate((h / (30.0 * leading)) as usize);
        (30.0, lines)
    }
}

fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c => c.to_string(),
        })
        .collect()
}

fn svg(p: &Poster, format: Format) -> Option<String> {
    let (w, h) = format.size();
    let (w, h) = (w as f32, h as f32);
    let story = format == Format::Story;
    // Stories hide their top and bottom behind buttons.
    let (pad, top, foot) = if story {
        (84.0, 270.0, 330.0)
    } else {
        (56.0, 56.0, 92.0)
    };
    let small = if story { 46.0 } else { 34.0 };
    let date = if story { 190.0 } else { 118.0 };
    let edge = h - foot;
    let paper = Some(p.paper.as_str())
        .filter(|c| look::is_colour(c))
        .unwrap_or("#ffffff");
    let ink = look::readable_ink(paper, Some(&p.ink));

    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="#d3d7d5"/><rect width="{w}" height="{edge}" fill="{paper}"/>"##
    );
    let drawn = motif::draw(&p.motif, paper, &ink, p.accent.as_deref());
    out.push_str(&drawn.replacen(
        "<svg ",
        &format!(r#"<svg x="0" y="0" width="{w}" height="{edge}" "#),
        1,
    ));
    // Perforation: here the stubs were.
    let pitch = if story { 30.0 } else { 24.0 };
    let holes = (w / pitch).round();
    for i in 0..=holes as i32 {
        let x = i as f32 * w / holes;
        let _ = write!(
            out,
            r##"<circle cx="{x:.1}" cy="{edge}" r="{:.1}" fill="#d3d7d5"/>"##,
            pitch * 0.3
        );
    }
    let mut text = |x: f32, y: f32, size: f32, family: &str, fill: &str, anchor: &str, s: &str| {
        let _ = write!(
            out,
            r#"<text x="{x:.1}" y="{y:.1}" font-size="{size:.1}" font-family="{family}" fill="{fill}" text-anchor="{anchor}">{}</text>"#,
            escape(s)
        );
    };
    let plain = Ruler::new(FONTS[2])?;
    let place = match p.city.is_empty() || p.city == p.venue {
        true => p.venue.clone(),
        false => format!("{}, {}", p.venue, p.city),
    };
    let kind_width = plain.width(&p.kind) * small;
    let room = w - 2.0 * pad - kind_width - 30.0;
    let shown = if plain.width(&place) * small > room {
        &p.venue
    } else {
        &place
    };
    let head = top + small * 0.8;
    text(pad, head, small, "HP Text, HP Text X", &ink, "start", shown);
    text(
        w - pad,
        head,
        small,
        "HP Text, HP Text X",
        &ink,
        "end",
        &p.kind,
    );

    // Date and time, always in our type.
    let base = edge - pad * 0.8;
    let narrow = Ruler::new(NARROW)?;
    let (day, hour) = if p.cancelled {
        ("Abgesagt", p.date.as_str())
    } else {
        (p.date.as_str(), p.time.as_str())
    };
    text(pad - 3.0, base, date, "HP Narrow", &ink, "start", day);
    let after = pad + narrow.width(day) * date + date * 0.2;
    text(after, base, date * 0.56, "HP Narrow", &ink, "start", hour);
    text(
        w - pad,
        base,
        small,
        "HP Text, HP Text X",
        &ink,
        "end",
        &p.price,
    );

    let (family, font, leading) = voice(p.face);
    let from = head + small * 0.9;
    let mut area = base - date * 0.95 - from;
    let mut parts = vec![p.title.as_str()];
    if !p.names.is_empty() {
        area -= small * 1.5;
        let mut title = p.title.clone();
        while plain.width(&title) * small > w - 2.0 * pad {
            title.pop();
        }
        let y = base - date * 0.95 - small * 0.3;
        text(pad, y, small, "HP Text, HP Text X", &ink, "start", &title);
        parts = p.names.iter().map(String::as_str).collect();
    }
    let (size, lines) = Ruler::new(font)?.fit(
        &parts,
        w - 2.0 * pad,
        area,
        leading,
        if story { 330.0 } else { 230.0 },
    );
    let family = format!("{family}, HP Narrow X, HP Text X");
    for (i, l) in lines.iter().enumerate() {
        let y = from + size * 0.82 + i as f32 * size * leading;
        text(pad - size * 0.02, y, size, &family, &ink, "start", l);
    }

    // Below the perforation: who hung it.
    let name = if story { 84.0 } else { 52.0 };
    let line = if story {
        edge + 130.0
    } else {
        h - (foot - name * 0.7) / 2.0
    };
    let tall = name * 1.35;
    text(
        pad + tall * 0.55,
        line,
        name,
        "HP Narrow",
        "#000000",
        "start",
        "happenings",
    );
    let s = tall / 791.0;
    let _ = write!(
        out,
        r##"<g transform="translate({:.1} {:.1}) scale({s:.4}) translate(-1385 -1986)"><path fill="#000" d="{COLUMN}"/>{POSTERS}</g>"##,
        pad,
        line + name * 0.2
    );
    out.push_str("</svg>");
    Some(out)
}

const COLUMN: &str = "M1695,1960.534C1695,1961.099 1694.904,1961.659 1694.717,1962.192C1692.688,1967.765 1676.305,1991 1544,1991C1411.695,1991 1395.312,1967.765 1393.286,1962.191C1393.099,1961.659 1393.003,1961.098 1393.003,1960.534C1393,1956.465 1393,1926.968 1393,1919.643C1393,1918.576 1393.342,1917.536 1393.975,1916.677C1397.281,1912.19 1408.246,1897.308 1415.152,1887.937C1418.951,1882.781 1421,1876.545 1421,1870.141C1421,1802.113 1421,1402.458 1421,1314.231C1421,1303.561 1415.333,1293.694 1406.116,1288.318C1399.056,1284.199 1391.335,1279.696 1387.481,1277.447C1385.945,1276.551 1385,1274.906 1385,1273.128C1385,1265.391 1385,1244.089 1385,1235.094C1385,1232.713 1386.679,1230.662 1389.013,1230.192C1409.571,1226.055 1503.301,1207.191 1534.135,1200.985C1540.646,1199.675 1547.354,1199.675 1553.865,1200.985C1584.699,1207.191 1678.429,1226.055 1698.987,1230.192C1701.321,1230.662 1703,1232.713 1703,1235.094C1703,1244.089 1703,1265.391 1703,1273.128C1703,1274.906 1702.055,1276.551 1700.519,1277.447C1696.665,1279.696 1688.944,1284.199 1681.884,1288.318C1672.667,1293.694 1667,1303.561 1667,1314.231C1667,1402.458 1667,1802.113 1667,1870.141C1667,1876.545 1669.049,1882.781 1672.848,1887.937C1679.754,1897.308 1690.719,1912.19 1694.025,1916.677C1694.658,1917.536 1695,1918.576 1695,1919.643C1695,1926.968 1695,1956.465 1695,1960.534Z";
const POSTERS: &str = r##"<path fill="#9db8f2" d="M1421.0 1376.0A123 21 0 0 0 1490.1 1394.9L1490.1 1644.9A123 21 0 0 1 1421.0 1626.0Z"/><path fill="#ff9fc6" d="M1421.0 1640.0A123 21 0 0 0 1490.1 1658.9L1490.1 1834.9A123 21 0 0 1 1421.0 1816.0Z"/><path fill="#ff9fc6" d="M1501.9 1395.7A123 21 0 0 0 1638.2 1389.5L1638.2 1569.5A123 21 0 0 1 1501.9 1575.7Z"/><path fill="#ffd43b" d="M1501.9 1589.7A123 21 0 0 0 1638.2 1583.5L1638.2 1829.5A123 21 0 0 1 1501.9 1835.7Z"/><path fill="#3fb87a" d="M1646.0 1387.7A123 21 0 0 0 1667.0 1376.0L1667.0 1676.0A123 21 0 0 1 1646.0 1687.7Z"/><path fill="#9db8f2" d="M1646.0 1701.7A123 21 0 0 0 1667.0 1690.0L1667.0 1816.0A123 21 0 0 1 1646.0 1827.7Z"/><path d="M1679,1326C1679,1326 1666.8,1347 1544,1347C1421.2,1347 1411,1326 1411,1326" fill="none" stroke="#d3d7d5" stroke-width="33.3" stroke-linecap="square"/><path d="M1679,1845C1679,1845 1666.8,1866 1544,1866C1421.2,1866 1411,1845 1411,1845" fill="none" stroke="#d3d7d5" stroke-width="33.3" stroke-linecap="square"/>"##;

/// The poster as PNG. Takes some hundredths of a second, so not on the thread that serves.
pub fn png(p: &Poster, format: Format) -> Option<Vec<u8>> {
    let tree = usvg::Tree::from_str(&svg(p, format)?, options()).ok()?;
    let (w, h) = format.size();
    let mut map = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut map.as_mut());
    map.encode_png().ok()
}

/// A name as lettering, black on nothing: what a house without a logo of its own prints instead
/// (ADR 0066). In the typeface of its posters, on as many lines as it needs to be large.
pub fn lettering(name: &str, face: Face) -> Option<Vec<u8>> {
    const W: f32 = 640.0;
    const H: f32 = 200.0;
    let name: String = name.trim().chars().take(80).collect();
    let (family, font, leading) = voice(face);
    let (size, lines) = Ruler::new(font)?.fit(&[&name], W, H, leading, H * 0.95);
    // Room for what hangs below the last line or leans out.
    let (w, h) = (W + 80.0, H + 80.0);
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">"#
    );
    for (i, l) in lines.iter().enumerate() {
        let y = 30.0 + size * 0.82 + i as f32 * size * leading;
        let _ = write!(
            out,
            r#"<text x="40" y="{y:.1}" font-size="{size:.1}" font-family="{family}, HP Narrow X, HP Text X">{}</text>"#,
            escape(l)
        );
    }
    out.push_str("</svg>");
    let tree = usvg::Tree::from_str(&out, options()).ok()?;
    let mut map = tiny_skia::Pixmap::new(w as u32, h as u32)?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut map.as_mut());
    map.encode_png().ok()
}

/// How wide a headline must be to stand on one line, on two, and so on, in units of its font
/// size: (lines, width). The stylesheet picks the largest size from it that fits its sheet.
/// Every part starts a new line. Words above `long` letters may be broken by the browser.
pub fn widths(face: Face, parts: &[&str], long: usize) -> Vec<(usize, f32)> {
    const MOST: usize = 12;
    let Some(ruler) = Ruler::new(voice(face).1) else {
        return Vec::new();
    };
    let space = ruler.width(" ");
    // (width, gap before it, rest of a broken word)
    let parts: Vec<Vec<(f32, f32, bool)>> = parts
        .iter()
        .map(|part| {
            let mut pieces = Vec::new();
            for word in part.split_whitespace() {
                for (i, piece) in word.split_inclusive('-').enumerate() {
                    let gap = if i == 0 { space } else { 0.0 };
                    let letters: Vec<char> = piece.chars().collect();
                    if letters.len() <= long {
                        pieces.push((ruler.width(piece), gap, false));
                        continue;
                    }
                    // Hyphenation is up to the browser, so this is only about where it breaks.
                    for (k, some) in letters.chunks(12).enumerate() {
                        let text: String = some.iter().chain(&['-']).collect();
                        let gap = if k == 0 { gap } else { 0.0 };
                        pieces.push((ruler.width(&text), gap, k > 0));
                    }
                }
            }
            pieces
        })
        .collect();
    let lines = |room: f32| {
        let (mut count, mut broken) = (0, 0);
        for part in &parts {
            let mut at = f32::INFINITY;
            for (width, gap, rest) in part {
                if at + gap + width <= room + 0.001 {
                    at += gap + width;
                } else {
                    count += 1;
                    broken = broken.max(usize::from(*rest));
                    at = *width;
                }
            }
        }
        // The browser may break earlier than we did and need one line more.
        count + broken
    };
    // Only the width of some run of words can be the width of the longest line.
    let mut rooms = Vec::new();
    for part in &parts {
        for from in 0..part.len().min(80) {
            let mut at = 0.0;
            for (i, (width, gap, _)) in part[from..].iter().take(80).enumerate() {
                at += width + if i == 0 { 0.0 } else { *gap };
                rooms.push(at);
            }
        }
    }
    let least = parts.iter().flatten().map(|p| p.0).fold(0.0, f32::max);
    rooms.retain(|r| *r >= least);
    rooms.sort_by(f32::total_cmp);
    let mut out: Vec<(usize, f32)> = Vec::new();
    // From narrow to wide the number of lines falls; the first width of each is the best.
    for room in rooms {
        let n = lines(room);
        if n > 0 && n <= MOST && out.last().is_none_or(|(m, _)| n < *m) {
            out.push((n, room));
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poster(title: &str) -> Poster {
        let mut p = Poster {
            title: title.into(),
            venue: "Hof 12".into(),
            city: "Wuppertal".into(),
            kind: "Konzert".into(),
            date: "Sa 26.12.".into(),
            time: "20:00".into(),
            price: "12 €".into(),
            ..Poster::default()
        };
        p.dress(Some(("#ff9fc6", Some("#7a0019"), Some("serif"))), None);
        p.motif = motif::invent(&[], title, None, 0);
        p
    }

    #[test]
    fn draws_both_formats() {
        for (format, w, h) in [(Format::Wide, 1200u32, 630u32), (Format::Story, 1080, 1920)] {
            let png = png(&poster("Hinterhof-Session"), format).unwrap();
            assert_eq!(&png[1..4], b"PNG");
            assert_eq!(png[16..20], w.to_be_bytes());
            assert_eq!(png[20..24], h.to_be_bytes());
        }
    }

    #[test]
    fn names_become_lettering() {
        let all = ["K20", "Pinakothek der Moderne", &"Wort ".repeat(40)];
        for face in [Face::Narrow, Face::Serif] {
            let made = all.map(|n| lettering(n, face).unwrap());
            assert!(made[0] != made[1] && made[1] != made[2]);
        }
    }

    #[test]
    fn headlines_are_measured_line_by_line() {
        let n = |parts: &[&str]| {
            let w = widths(Face::Narrow, parts, 14);
            assert!(w.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 > w[1].1));
            w.into_iter().map(|w| w.0).collect::<Vec<_>>()
        };
        assert_eq!(n(&["Clubnight"]), [1]);
        assert_eq!(n(&["Lange Nacht"]), [1, 2]);
        // Every name starts a line; the two with a space may take a second one.
        assert_eq!(n(&["DJ Nordbahn", "Rasterfeld", "Lotte Fluss"]), [3, 4, 5]);
        assert!(n(&[]).is_empty());
        assert!(!n(&[&"Wort ".repeat(40)]).is_empty());
    }

    #[test]
    fn people_lead_in_the_picture() {
        let mut p = poster("Clubnight");
        p.names = vec!["DJ Nordbahn".into(), "Rasterfeld".into()];
        let svg = svg(&p, Format::Wide).unwrap();
        let at = |s: &str| svg.find(s).unwrap();
        assert!(svg.contains("Clubnight") && at("DJ Nordbahn") < at("Rasterfeld"));
        assert!(png(&p, Format::Story).is_some());
    }

    #[test]
    fn every_title_finds_room() {
        let r = Ruler::new(NARROW).unwrap();
        let long = "Donaudampfschifffahrtsgesellschaft ".repeat(20);
        for t in [
            "Ö",
            "Was wäre, wenn das Tal autofrei wäre?",
            long.as_str(),
            &"x".repeat(200),
            "東京 <b>&",
        ] {
            let (size, lines) = r.fit(&[t], 1088.0, 300.0, 0.88, 230.0);
            assert!(!lines.is_empty(), "{t}");
            assert!(lines.len() as f32 * size * 0.88 <= 301.0, "{t}");
            assert!(lines.iter().all(|l| r.width(l) * size <= 1089.0), "{t}");
            assert!(png(&poster(t), Format::Wide).is_some());
        }
    }
}
