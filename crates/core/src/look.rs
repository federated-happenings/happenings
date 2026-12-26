//! Guest colours (DESIGN.md, Guests): a venue brings two colours, we make sure they can be read.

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
    fn weak_ink_becomes_black_or_white() {
        assert_eq!(readable_ink("#ff9fc6", Some("#7a0019")), "#7a0019");
        assert_eq!(readable_ink("#ff6a2b", Some("#ffd43b")), "#000000");
        assert_eq!(readable_ink("#180a33", None), "#ffffff");
    }

    #[test]
    fn colours_cannot_smuggle_css() {
        assert!(!is_colour("red;background:url(x)"));
        assert!(!is_colour("#12345é"));
    }
}
