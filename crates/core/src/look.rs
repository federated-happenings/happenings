//! Guest colours (DESIGN.md, Guests): a venue brings two colours, we make sure they can be read.

use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// The typeface a guest's titles speak in. `Narrow` is ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Face {
    #[default]
    Narrow,
    Wide,
    Serif,
    Mono,
    Round,
}

impl Face {
    pub const ALL: [Face; 5] = [
        Face::Narrow,
        Face::Wide,
        Face::Serif,
        Face::Mono,
        Face::Round,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Face::Narrow => "narrow",
            Face::Wide => "wide",
            Face::Serif => "serif",
            Face::Mono => "mono",
            Face::Round => "round",
        }
    }
}

impl FromStr for Face {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, ()> {
        Face::ALL.into_iter().find(|f| f.as_str() == s).ok_or(())
    }
}

/// How one sheet looks, as it travels between instances.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Look {
    pub paper: String,
    pub ink: String,
    /// As text, because a newer version may know more faces than we do.
    #[serde(default)]
    pub face: Option<String>,
}

impl Look {
    /// `None` without two proper colours. A face we do not have is left out.
    pub fn accept(mut self) -> Option<Look> {
        self.face = self.face.filter(|f| f.parse::<Face>().is_ok());
        (is_colour(&self.paper) && is_colour(&self.ink)).then_some(self)
    }
}

/// Relative luminance after WCAG 2. `None` if the colour is not `#rrggbb`.
fn luminance(hex: &str) -> Option<f64> {
    let hex = hex
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.is_ascii())?;
    let mut sum = 0.0;
    for (i, weight) in [0.2126, 0.7152, 0.0722].into_iter().enumerate() {
        let v = f64::from(u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?) / 255.0;
        sum += weight
            * if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            };
    }
    Some(sum)
}

pub fn is_colour(hex: &str) -> bool {
    luminance(hex).is_some()
}

pub fn contrast(a: &str, b: &str) -> Option<f64> {
    let (a, b) = (luminance(a)?, luminance(b)?);
    Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
}

/// The ink a guest asked for if it reaches 4.5:1 on their paper, otherwise black or white.
pub fn readable_ink(paper: &str, wanted: Option<&str>) -> String {
    match wanted {
        Some(ink) if contrast(paper, ink).is_some_and(|c| c >= 4.5) => ink.to_owned(),
        _ if contrast(paper, "#000000") >= contrast(paper, "#ffffff") => "#000000".into(),
        _ => "#ffffff".into(),
    }
}

/// A whole page in a guest's colours: their wall, their ink, and a surface in between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub wall: String,
    pub surface: String,
    pub ink: String,
    /// For secondary text.
    pub ink_2: String,
}

/// `None` if the paper is not a colour. All text reaches 4.5:1, on the wall and on the surface.
pub fn theme(paper: &str, wanted: Option<&str>) -> Option<Theme> {
    if !is_colour(paper) {
        return None;
    }
    let ink = readable_ink(paper, wanted);
    let readable = |a: &str, b: &str| contrast(a, b).is_some_and(|c| c >= 4.5);
    // Away from the ink if there is room, so text gains contrast; else a little towards it.
    let away = if contrast(&ink, "#ffffff") > contrast(&ink, "#000000") {
        "#ffffff"
    } else {
        "#000000"
    };
    let lift = mix(paper, away, 0.35)?;
    let surface = if contrast(paper, &lift)? >= 1.12 {
        lift
    } else {
        [0.16, 0.12, 0.08, 0.05]
            .into_iter()
            .filter_map(|t| mix(paper, &ink, t))
            .find(|s| readable(s, &ink))
            .unwrap_or_else(|| paper.to_owned())
    };
    let ink_2 = [0.3, 0.2, 0.1]
        .into_iter()
        .filter_map(|t| mix(&ink, paper, t))
        .find(|i| readable(i, paper) && readable(i, &surface))
        .unwrap_or_else(|| ink.clone());
    Some(Theme {
        wall: paper.to_owned(),
        surface,
        ink,
        ink_2,
    })
}

/// The wall behind a sheet catches its colour, `most` at the most and only as strongly as
/// secondary text allows.
pub fn flood(paper: &str, wall: &str, ink_2: &str, most: f64) -> String {
    [0.55, 0.45, 0.35, 0.25, 0.15, 0.08]
        .into_iter()
        .filter(|t| *t <= most)
        .filter_map(|t| mix(wall, paper, t))
        .find(|c| contrast(c, ink_2).is_some_and(|r| r >= 4.5))
        .unwrap_or_else(|| wall.to_owned())
}

/// `t` of the way from `a` to `b`.
fn mix(a: &str, b: &str, t: f64) -> Option<String> {
    let part = |hex: &str, i: usize| u8::from_str_radix(hex.get(1 + i * 2..3 + i * 2)?, 16).ok();
    let mut out = String::from("#");
    for i in 0..3 {
        let (x, y) = (f64::from(part(a, i)?), f64::from(part(b, i)?));
        out.push_str(&format!("{:02x}", (x + (y - x) * t).round() as u8));
    }
    Some(out)
}

/// The two numbers a sheet needs to fit its title: longest word and all characters.
/// Browsers hyphenate words above 14 letters, so those count as the 12 letters that stay on a line.
pub fn fit(title: &str) -> (usize, usize) {
    let longest = title
        .split(|c: char| c.is_whitespace() || c == '-' || c == '/')
        .map(|w| w.chars().count())
        .map(|n| if n > 14 { 12 } else { n })
        .max()
        .unwrap_or(0);
    (longest.max(4), title.chars().count().max(10))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flooded_wall_stays_readable() {
        for paper in ["#ffe600", "#111111", "#ffffff", "#0b3d91", "#e30613"] {
            for (wall, ink) in [("#ece9e2", "#524e47"), ("#161818", "#b9bebb")] {
                assert!(
                    contrast(&flood(paper, wall, ink, 0.55), ink).unwrap() >= 4.5,
                    "{paper}"
                );
            }
        }
        assert_ne!(flood("#ffe600", "#ece9e2", "#524e47", 0.55), "#ece9e2");
    }

    #[test]
    fn weak_ink_becomes_black_or_white() {
        assert_eq!(readable_ink("#ff9fc6", Some("#7a0019")), "#7a0019");
        assert_eq!(readable_ink("#ff6a2b", Some("#ffd43b")), "#000000");
        assert_eq!(readable_ink("#180a33", None), "#ffffff");
    }

    #[test]
    fn every_theme_can_be_read() {
        for paper in [
            "#ff9fc6", "#0c0c0c", "#ffffff", "#000000", "#7d1128", "#e6ff3f", "#808080", "#ff4f00",
            "#1d4ed8", "#777777",
        ] {
            for ink in [None, Some("#b6ff9c"), Some("#7a0019"), Some("#ffd9e4")] {
                let t = theme(paper, ink).unwrap();
                for (text, on) in [
                    (&t.ink, &t.wall),
                    (&t.ink, &t.surface),
                    (&t.ink_2, &t.wall),
                    (&t.ink_2, &t.surface),
                ] {
                    let c = contrast(text, on).unwrap();
                    assert!(c >= 4.5, "{paper} {ink:?}: {text} on {on} is {c:.1}");
                }
            }
        }
        assert_eq!(theme("red", None), None);
    }

    #[test]
    fn colours_cannot_smuggle_css() {
        assert!(!is_colour("red;background:url(x)"));
        assert!(!is_colour("#12345é"));
    }
}
