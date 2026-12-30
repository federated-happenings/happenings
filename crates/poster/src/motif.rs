//! Draws motifs, and makes them up for events without a poster of their own (ADR 0031).

use happenings_core::look;
use happenings_core::motif::{Form, Piece, COLUMNS, ROWS};
use happenings_core::Stock;
use std::fmt::Write;

/// Units of the drawing per unit of the motif.
const UNIT: f32 = 10.0;

/// As inline SVG that fills its sheet. `accent`: the second colour, if there is one. Text stands
/// on it, so everything stays pale enough for 4.5:1.
pub fn draw(motif: &[Piece], paper: &str, ink: &str, accent: Option<&str>) -> String {
    if motif.is_empty() {
        return String::new();
    }
    let (w, h) = (f32::from(COLUMNS) * UNIT, f32::from(ROWS) * UNIT);
    let accent = accent.map(|a| legible(paper, ink, a));
    let mut out = format!(
        r#"<svg class="hp-motif" viewBox="0 0 {w} {h}" preserveAspectRatio="xMidYMid slice" aria-hidden="true">"#
    );
    // One group for all shades, so that they do not grow darker where they overlap.
    let _ = write!(
        out,
        r#"<g fill="{ink}" stroke="{ink}" stroke-width="0" opacity="{:.2}">"#,
        shade(paper, ink)
    );
    let (second, first): (Vec<&Piece>, Vec<&Piece>) =
        motif.iter().partition(|p| p.accent && accent.is_some());
    first.iter().for_each(|p| piece(&mut out, p));
    out.push_str("</g>");
    if let Some(a) = accent.filter(|_| !second.is_empty()) {
        let _ = write!(
            out,
            r#"<g data-second fill="{a}" stroke="{a}" stroke-width="0">"#
        );
        second.iter().for_each(|p| piece(&mut out, p));
        out.push_str("</g>");
    }
    out.push_str("</svg>");
    out
}

fn piece(out: &mut String, p: &Piece) {
    let (w, h) = (f32::from(p.w) * UNIT, f32::from(p.h) * UNIT);
    let (x, y) = (f32::from(p.x) * UNIT, f32::from(p.y) * UNIT);
    // Drawn upright and then turned within its box.
    let (a, b) = if p.turn % 2 == 1 { (h, w) } else { (w, h) };
    let _ = write!(
        out,
        r#"<g transform="translate({} {}) rotate({}) translate({} {})">"#,
        x + w / 2.0,
        y + h / 2.0,
        u32::from(p.turn % 4) * 90,
        -a / 2.0,
        -b / 2.0
    );
    let _ = match p.form {
        Form::Disc => write!(
            out,
            r#"<ellipse cx="{0}" cy="{1}" rx="{0}" ry="{1}"/>"#,
            a / 2.0,
            b / 2.0
        ),
        Form::Ring => {
            let line = a.min(b) * 0.16;
            write!(
                out,
                r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" fill="none" stroke-width="{line}"/>"#,
                a / 2.0,
                b / 2.0,
                (a - line) / 2.0,
                (b - line) / 2.0
            )
        }
        Form::Half => write!(out, r#"<path d="M0 {b}A{} {b} 0 0 1 {a} {b}Z"/>"#, a / 2.0),
        Form::Quarter => write!(out, r#"<path d="M0 0H{a}A{a} {b} 0 0 1 0 {b}Z"/>"#),
        Form::Block => write!(out, r#"<path d="M0 0H{a}V{b}H0Z"/>"#),
        Form::Triangle => write!(out, r#"<path d="M0 {b}L{} 0L{a} {b}Z"/>"#, a / 2.0),
        Form::Stripes => {
            let n = (b / UNIT).max(1.0) as usize;
            out.push_str("<path d=\"");
            for i in 0..n {
                let _ = write!(out, "M0 {}h{a}v5h-{a}z", i as f32 * UNIT + 2.5);
            }
            write!(out, "\"/>")
        }
        Form::Dots => {
            // At most eight a side, so a large field stays short.
            let step = UNIT.max(a.max(b) / 8.0);
            let r = step * 0.27;
            let (n, m) = ((a / step).round() as usize, (b / step).round() as usize);
            out.push_str("<path d=\"");
            for i in 0..n {
                for k in 0..m {
                    let (cx, cy) = ((i as f32 + 0.5) * step - r, (k as f32 + 0.5) * step);
                    let _ = write!(
                        out,
                        "M{cx:.1} {cy:.1}a{r:.1} {r:.1} 0 1 0 {0:.1} 0a{r:.1} {r:.1} 0 1 0 -{0:.1} 0z",
                        2.0 * r
                    );
                }
            }
            write!(out, "\"/>")
        }
        Form::Wave => {
            let n = (a / (3.0 * UNIT)).round().max(1.0) as usize;
            let step = a / n as f32;
            let line = (b * 0.3).min(UNIT * 1.5);
            let (mid, up) = (b / 2.0, (b - line) * 0.9);
            let _ = write!(
                out,
                r#"<path fill="none" stroke-width="{line}" d="M0 {mid}"#
            );
            for i in 0..n {
                let up = if i % 2 == 0 { -up } else { up };
                let _ = write!(out, "q{} {up} {step} 0", step / 2.0);
            }
            write!(out, "\"/>")
        }
        Form::Arch => {
            let r = a / 2.0;
            let top = r.min(b);
            write!(
                out,
                r#"<path d="M0 {b}V{top}A{r} {top} 0 0 1 {a} {top}V{b}Z"/>"#
            )
        }
        Form::Unknown => Ok(()),
    };
    out.push_str("</g>");
}

fn channels(hex: &str) -> [f32; 3] {
    let at = |i: usize| {
        let part = hex.get(i..i + 2);
        f32::from(
            part.and_then(|p| u8::from_str_radix(p, 16).ok())
                .unwrap_or(0),
        )
    };
    [at(1), at(3), at(5)]
}

/// `t` of the way from one colour to the other.
fn mix(from: &str, to: &str, t: f32) -> String {
    let (a, b) = (channels(from), channels(to));
    let c = |i: usize| (a[i] + (b[i] - a[i]) * t).round() as u8;
    format!("#{:02x}{:02x}{:02x}", c(0), c(1), c(2))
}

fn readable(ink: &str, ground: &str) -> bool {
    look::contrast(ink, ground).is_some_and(|c| c >= 4.5)
}

/// How much ink a shade takes.
fn shade(paper: &str, ink: &str) -> f32 {
    const MOST: f32 = 0.16;
    (0..=16)
        .map(|i| MOST - i as f32 * 0.01)
        .find(|t| readable(ink, &mix(paper, ink, *t)))
        .unwrap_or(0.0)
}

/// The colour itself, or as much of it as lets the ink be read on it. The edge of a shape runs
/// through the letters, so it takes more than 4.5:1 where the paper has it to give.
fn legible(paper: &str, ink: &str, colour: &str) -> String {
    let most = look::contrast(ink, paper).unwrap_or(0.0);
    let least = ((4.5 + most) / 2.0).clamp(4.5, 7.0);
    (0..=20)
        .map(|i| mix(colour, paper, i as f32 / 20.0))
        .find(|c| look::contrast(ink, c).is_some_and(|c| c >= least))
        .unwrap_or_else(|| paper.to_owned())
}

/// Numbers that look random but are the same everywhere for the same event.
struct Dice(u64);

impl Dice {
    fn of(seed: &str) -> Dice {
        // FNV-1a, because the standard hasher may change between versions.
        Dice(seed.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        }))
    }

    /// 0 to n - 1.
    fn roll(&mut self, n: i8) -> i8 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n.max(1) as u64) as i8
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.roll(from.len() as i8) as usize]
    }
}

fn at(form: Form, x: i8, y: i8, w: i8, h: i8) -> Piece {
    Piece {
        form,
        x,
        y,
        w,
        h,
        turn: 0,
        accent: false,
    }
}

/// A motif for an event without one: made from the names on the poster, so it is always the
/// same for the same people and needs no model. `throw` asks for another one.
pub fn invent(names: &[String], title: &str, stock: Option<Stock>, throw: u32) -> Vec<Piece> {
    let words = if names.is_empty() {
        title.to_owned()
    } else {
        names.join(" ")
    };
    let mut dice = Dice::of(&format!("{}/{throw}", words.to_lowercase()));
    let kinds: &[fn(&mut Dice, &str) -> Vec<Piece>] = match stock {
        Some(Stock::Loud) => &[rhythm, circles, waves],
        Some(Stock::Watch) => &[beam, circles, arches],
        Some(Stock::Join) => &[tiles, arches, beam],
        None => &[tiles, waves, circles],
    };
    // Each throw another kind, so that a new one is really new.
    let first = dice_kind(&words, kinds.len());
    kinds[(first + throw as usize) % kinds.len()](&mut dice, &words)
}

fn dice_kind(words: &str, n: usize) -> usize {
    Dice::of(&words.to_lowercase()).roll(n as i8) as usize
}

/// The letters of the names as bars: every line-up has its own rhythm.
fn rhythm(dice: &mut Dice, words: &str) -> Vec<Piece> {
    let letters: Vec<u32> = words
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(u32::from)
        .collect();
    let down = dice.roll(2) == 0;
    (0..COLUMNS)
        .filter_map(|x| {
            let letter = letters.get(x as usize % letters.len().max(1))?;
            let h = 2 + (letter.wrapping_mul(7) % 12) as i8;
            let y = if down { 0 } else { ROWS - h };
            // A gap now and then, like a pause.
            (letter % 7 != 0).then(|| at(Form::Block, x, y, 1, h))
        })
        .collect()
}

fn circles(dice: &mut Dice, _: &str) -> Vec<Piece> {
    let big = 9 + dice.roll(5);
    let (x, y) = (dice.pick(&[-4, 3, 5]), dice.pick(&[-3, 2, 7]));
    let mut out = vec![at(dice.pick(&[Form::Disc, Form::Ring]), x, y, big, big)];
    let small = 3 + dice.roll(3);
    let there = if x < 0 { 8 } else { 0 };
    out.push(at(Form::Disc, there, 12 - y / 2, small, small));
    out.push(at(Form::Dots, 12 - there - 4, 1 + dice.roll(3), 4, 4));
    out
}

fn waves(dice: &mut Dice, _: &str) -> Vec<Piece> {
    let from = 5 + dice.roll(4);
    let mut out: Vec<Piece> = (0..4)
        .map(|i| at(Form::Wave, -1, from + i * 3, 14, 3))
        .collect();
    let sun = 4 + dice.roll(3);
    out.push(at(Form::Disc, dice.roll(8), from - sun - 1, sun, sun));
    out
}

fn tiles(dice: &mut Dice, _: &str) -> Vec<Piece> {
    const FORMS: [Form; 6] = [
        Form::Quarter,
        Form::Quarter,
        Form::Half,
        Form::Disc,
        Form::Block,
        Form::Triangle,
    ];
    let mut out = Vec::new();
    for y in 0..5 {
        for x in 0..3 {
            if dice.roll(5) < 3 {
                let mut p = at(dice.pick(&FORMS), x * 4, y * 4 - 1, 4, 4);
                p.turn = dice.roll(4) as u8;
                out.push(p);
            }
        }
    }
    out
}

/// Light from a lamp above, as on a stage or from a projector.
fn beam(dice: &mut Dice, _: &str) -> Vec<Piece> {
    let lamp = 1 + dice.roll(8);
    let (from, wide) = (dice.roll(4), 8 + dice.roll(5));
    let foot = 3 + dice.roll(2);
    vec![
        at(Form::Disc, lamp, from - 1, 2, 2),
        at(Form::Triangle, lamp + 1 - wide / 2, from, wide, ROWS - from),
        at(
            Form::Half,
            dice.pick(&[-1, 5, 8]),
            ROWS - foot,
            2 * foot,
            foot,
        ),
    ]
}

fn arches(dice: &mut Dice, _: &str) -> Vec<Piece> {
    let wide = dice.pick(&[3, 4, 6]);
    (0..COLUMNS / wide)
        .map(|i| {
            let y = 2 + dice.roll(10);
            at(Form::Arch, i * wide, y, wide, ROWS - y)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_has_a_motif_and_always_the_same() {
        let names = |n: &str| vec![n.to_owned()];
        for stock in [
            None,
            Some(Stock::Loud),
            Some(Stock::Watch),
            Some(Stock::Join),
        ] {
            for name in ["Lotte Fluss", "Trafo Süd", "Ö", "!!!", "東京"] {
                let one = invent(&names(name), "Konzert", stock, 0);
                assert!(!one.is_empty(), "{name}");
                assert_eq!(one, invent(&names(name), "Clubnacht", stock, 0));
                assert_ne!(one, invent(&names(name), "Konzert", stock, 1));
                assert!(draw(&one, "#ffd43b", "#000000", None).ends_with("</g></svg>"));
            }
        }
    }

    #[test]
    fn text_can_be_read_on_every_motif() {
        for (paper, ink) in [
            ("#ffffff", "#000000"),
            ("#0c0c0c", "#b6ff9c"),
            ("#ff9fc6", "#7a0019"),
            ("#767676", "#ffffff"),
        ] {
            let t = shade(paper, ink);
            assert!(readable(ink, &mix(paper, ink, t)), "{paper}");
            for accent in ["#ff0000", "#000000", "#ffffff", "#00ff88"] {
                assert!(
                    readable(ink, &legible(paper, ink, accent)),
                    "{paper} {accent}"
                );
                // The glass has to know which shapes are not shades of the ink.
                let mut disc = at(Form::Disc, 0, 0, 4, 4);
                disc.accent = true;
                let drawn = draw(&[disc], paper, ink, Some(accent));
                assert_eq!(drawn.matches("<g data-second ").count(), 1);
            }
        }
    }
}
