//! How does a guest usually look? Reads paper, ink, typeface and mark from their website.
//!
//! Plain rules, no model: what the style sheets say about the page, its headings and its
//! strongest colour. The result is a proposal; whoever runs the instance can change it.

use crate::reader::{ReadError, Reader};
use happenings_core::look::{self, Face};
use image::{DynamicImage, GenericImageView, GrayAlphaImage, ImageFormat, LumaA};
use scraper::{ElementRef, Html, Selector};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Cursor;
use url::Url;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Style {
    pub paper: Option<String>,
    pub ink: Option<String>,
    pub face: Face,
    pub mark: Option<Mark>,
}

/// A mark as a mask: one colour with transparency, cropped. Made by us from their picture, so
/// nothing foreign is stored or sent to browsers.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub png: Vec<u8>,
    pub ratio: f64,
}

impl Mark {
    /// Changes with the picture; part of its address.
    pub fn version(&self) -> String {
        let digest = Sha256::digest(&self.png);
        digest.iter().take(6).map(|b| format!("{b:02x}")).collect()
    }
}

/// Style sheets to look at; the first ones decide how a site looks.
const MAX_SHEETS: usize = 6;
const MAX_LOGOS: usize = 3;

pub async fn read(reader: &Reader, address: &str) -> Result<Style, ReadError> {
    let (url, html) = reader.page(address).await?;
    let (sheets, own, logos) = survey(&html, &url);
    // Linked sheets come before what the page itself adds.
    let mut css = String::new();
    for sheet in sheets.into_iter().take(MAX_SHEETS) {
        if let Ok(bytes) = reader.bytes(&sheet).await {
            css.push_str(&String::from_utf8_lossy(&bytes));
            css.push('\n');
        }
    }
    css.push_str(&own);
    let theme = theme_colour(&html);
    let mut style = judge(&css, theme.as_deref());
    for logo in logos.into_iter().take(MAX_LOGOS) {
        let bytes = match logo {
            Logo::Inline(svg) => svg.into_bytes(),
            Logo::At(url) => match reader.bytes(&url).await {
                Ok(b) => b,
                Err(_) => continue,
            },
        };
        // Drawing takes a moment; other requests need not wait for it.
        let mark = tokio::task::spawn_blocking(move || mark(&bytes)).await;
        if let Ok(Some(m)) = mark {
            style.mark = Some(m);
            break;
        }
    }
    Ok(style)
}

enum Logo {
    Inline(String),
    At(Url),
}

fn theme_colour(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let s = Selector::parse(r#"meta[name="theme-color"]"#).ok()?;
    let found = doc
        .select(&s)
        .find_map(|e| colour(e.value().attr("content")?));
    found
}

/// Addresses of style sheets, CSS inside the page, and pictures that may be the mark.
fn survey(html: &str, base: &Url) -> (Vec<Url>, String, Vec<Logo>) {
    let doc = Html::parse_document(html);
    let all = |css: &str| -> Vec<ElementRef> {
        Selector::parse(css).map_or(Vec::new(), |s| doc.select(&s).collect())
    };
    let sheets = all("link[rel~=stylesheet][href]")
        .iter()
        .filter(|e| e.value().attr("media") != Some("print"))
        .filter_map(|e| base.join(e.value().attr("href")?).ok())
        .collect();
    let mut css: String = all("style")
        .iter()
        .flat_map(|e| e.text())
        .collect::<Vec<_>>()
        .join("\n");
    for tag in ["html", "body"] {
        if let Some(inline) = all(tag).first().and_then(|e| e.value().attr("style")) {
            css.push_str(&format!("\n{tag}{{{inline}}}"));
        }
    }
    let says_logo = |e: &ElementRef| {
        let v = e.value();
        ["class", "id", "alt", "src", "aria-label"]
            .iter()
            .filter_map(|a| v.attr(a))
            .any(|t| t.to_ascii_lowercase().contains("logo"))
    };
    let mut logos = Vec::new();
    for e in all("img, svg") {
        let near = e
            .ancestors()
            .filter_map(ElementRef::wrap)
            .take(4)
            .any(|p| says_logo(&p) && !matches!(p.value().name(), "body" | "html"));
        if !says_logo(&e) && !near {
            continue;
        }
        if e.value().name() == "svg" {
            let mut svg = e.html();
            if !svg.contains("xmlns=") {
                svg = svg.replacen("<svg", r#"<svg xmlns="http://www.w3.org/2000/svg""#, 1);
            }
            logos.push(Logo::Inline(svg));
        } else if let Some(url) = ["src", "data-src", "data-lazy-src"]
            .iter()
            .filter_map(|a| e.value().attr(a))
            .find(|s| !s.starts_with("data:"))
            .and_then(|s| base.join(s).ok())
        {
            logos.push(Logo::At(url));
        }
    }
    (sheets, css, logos)
}

// Colours and typeface

fn judge(css: &str, theme: Option<&str>) -> Style {
    let rules = rules(css);
    let mut vars: HashMap<&str, &str> = HashMap::new();
    for (selector, body) in &rules {
        let root = selector.split(',').map(str::trim);
        if root
            .into_iter()
            .any(|s| matches!(s, ":root" | "html" | "body" | ":host"))
        {
            vars.extend(declarations(body).filter(|(k, _)| k.starts_with("--")));
        }
    }
    let resolve = |value: &str| -> String {
        let mut v = value.to_owned();
        // Variables may point to variables, but not forever.
        for _ in 0..5 {
            let Some(start) = v.find("var(") else { break };
            let Some(len) = v[start..].find(')') else {
                break;
            };
            let inner = v[start + 4..start + len].to_owned();
            let (name, fallback) = inner.split_once(',').unwrap_or((&inner, ""));
            let with = vars
                .get(name.trim())
                .copied()
                .unwrap_or(fallback)
                .to_owned();
            v.replace_range(start..=start + len, &with);
        }
        v
    };

    let (mut page, mut text) = (None, None);
    let (mut body_font, mut head_font) = (None, None);
    let mut accents: HashMap<String, f64> = HashMap::new();
    if let Some(t) = theme.filter(|t| vivid(t)) {
        *accents.entry(t.to_owned()).or_default() += 30.0;
    }
    for (selector, body) in &rules {
        let parts: Vec<&str> = selector.split(',').map(str::trim).collect();
        let is_page = parts
            .iter()
            .any(|s| matches!(*s, "html" | "body" | ":root"));
        let is_heading = parts
            .iter()
            .any(|s| matches!(*s, "h1" | "h2" | "h3") || s.ends_with(" h1") || s.ends_with(" h2"));
        // Where a brand shows its colour, as opposed to warnings and third-party widgets.
        let prominent = [
            "header", "nav", "btn", "button", "brand", "hero", "h1", "h2", "logo",
        ]
        .iter()
        .any(|w| selector.contains(w))
            || parts.contains(&"a");
        let noise = [
            "error",
            "alert",
            "warning",
            "success",
            "danger",
            "wp-block",
            "has-",
            "cookie",
            "facebook",
            "instagram",
        ]
        .iter()
        .any(|w| selector.contains(w));
        for (key, value) in declarations(body) {
            match key {
                "background" | "background-color" => {
                    if let Some(c) = colour(&resolve(value)) {
                        if is_page {
                            page = Some(c.clone());
                        }
                        if vivid(&c) && !noise {
                            *accents.entry(c).or_default() += if prominent { 6.0 } else { 2.0 };
                        }
                    }
                }
                "color" => {
                    if let Some(c) = colour(&resolve(value)) {
                        if is_page {
                            text = Some(c.clone());
                        }
                        if vivid(&c) && !noise {
                            *accents.entry(c).or_default() += if prominent { 3.0 } else { 1.0 };
                        }
                    }
                }
                "font-family" if is_heading => head_font = Some(resolve(value)),
                "font-family" if is_page => body_font = Some(resolve(value)),
                _ => {}
            }
        }
    }
    // Equal votes must not depend on the order of a hash map.
    let accent = accents
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(c, _)| c);
    let readable = |ink: &str, on: &str| look::contrast(ink, on).is_some_and(|c| c >= 4.5);
    let (paper, ink) = match (page, accent) {
        // A coloured or dark page is already a poster.
        (Some(p), accent)
            if vivid(&p) || look::contrast(&p, "#ffffff").is_some_and(|c| c > 3.0) =>
        {
            let ink = accent
                .filter(|a| readable(a, &p))
                .or(text.filter(|t| readable(t, &p)))
                .unwrap_or_else(|| look::readable_ink(&p, None));
            (Some(p), Some(ink))
        }
        // A white page with one strong colour: the colour is what people remember.
        (page, Some(a)) => {
            let ink = page
                .filter(|p| readable(p, &a))
                .or(text.filter(|t| readable(t, &a)))
                .unwrap_or_else(|| look::readable_ink(&a, None));
            (Some(a), Some(ink))
        }
        (Some(p), None) => {
            let ink = look::readable_ink(&p, text.as_deref());
            (Some(p), Some(ink))
        }
        (None, None) => (None, None),
    };
    Style {
        paper,
        ink,
        face: head_font
            .or(body_font)
            .as_deref()
            .and_then(face)
            .unwrap_or_default(),
        mark: None,
    }
}

/// The closest of our faces. The first family that says something about itself decides.
fn face(families: &str) -> Option<Face> {
    const HINTS: [(&str, Face); 41] = [
        ("mono", Face::Mono),
        ("courier", Face::Mono),
        ("consolas", Face::Mono),
        ("menlo", Face::Mono),
        ("typewriter", Face::Mono),
        ("condensed", Face::Narrow),
        ("narrow", Face::Narrow),
        ("compressed", Face::Narrow),
        ("oswald", Face::Narrow),
        ("bebas", Face::Narrow),
        ("anton", Face::Narrow),
        ("league gothic", Face::Narrow),
        ("impact", Face::Narrow),
        ("fjalla", Face::Narrow),
        ("bricolage", Face::Narrow),
        ("rounded", Face::Round),
        ("nunito", Face::Round),
        ("fredoka", Face::Round),
        ("baloo", Face::Round),
        ("quicksand", Face::Round),
        ("comfortaa", Face::Round),
        ("comic", Face::Round),
        ("sans", Face::Wide),
        ("grotesk", Face::Wide),
        ("grotesque", Face::Wide),
        ("helvetica", Face::Wide),
        ("arial", Face::Wide),
        ("inter", Face::Wide),
        ("roboto", Face::Wide),
        ("montserrat", Face::Wide),
        ("poppins", Face::Wide),
        ("futura", Face::Wide),
        ("serif", Face::Serif),
        ("georgia", Face::Serif),
        ("times", Face::Serif),
        ("garamond", Face::Serif),
        ("playfair", Face::Serif),
        ("merriweather", Face::Serif),
        ("bodoni", Face::Serif),
        ("baskerville", Face::Serif),
        ("didot", Face::Serif),
    ];
    families.split(',').find_map(|f| {
        let f = f.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
        HINTS
            .iter()
            .find(|(h, _)| f.contains(h))
            .map(|(_, face)| *face)
    })
}

/// (selector, declarations) of all rules, also inside @media and @layer.
fn rules(css: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let (mut start, mut open): (usize, Option<usize>) = (0, None);
    let mut comment = false;
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'*' if comment && bytes.get(i + 1) == Some(&b'/') => {
                comment = false;
                i += 1;
                if open.is_none() {
                    start = i + 1;
                }
            }
            _ if comment => {}
            b'/' if bytes.get(i + 1) == Some(&b'*') => comment = true,
            // A brace inside a block: the outer one was @media or the like.
            b'{' => {
                if let Some(o) = open {
                    start = o + 1;
                }
                // After a nested rule's end, the selector begins there.
                open = Some(i);
                let selector = css[start..i].trim();
                let selector = selector
                    .rsplit(['}', ';'])
                    .next()
                    .unwrap_or(selector)
                    .trim();
                if !selector.starts_with('@') {
                    if let Some(end) = css[i + 1..].find(['}', '{']) {
                        let end = i + 1 + end;
                        if bytes[end] == b'}' {
                            out.push((selector, &css[i + 1..end]));
                            i = end;
                            start = i + 1;
                            open = None;
                        }
                    }
                } else {
                    start = i + 1;
                    open = None;
                }
            }
            b'}' => {
                start = i + 1;
                open = None;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn declarations(body: &str) -> impl Iterator<Item = (&str, &str)> {
    body.split(';').filter_map(|d| {
        let (k, v) = d.split_once(':')?;
        let v = v.trim().trim_end_matches("!important").trim();
        Some((k.trim(), v))
    })
}

/// The colour in a CSS value as `#rrggbb`. `None` for none, and for see-through ones.
fn colour(value: &str) -> Option<String> {
    let v = value.trim().to_ascii_lowercase();
    if v.contains("gradient") || v.contains("url(") {
        return None;
    }
    if let Some(start) = v.find('#') {
        let hex: String = v[start + 1..]
            .chars()
            .take_while(char::is_ascii_hexdigit)
            .collect();
        let double = |s: &str| s.chars().flat_map(|c| [c, c]).collect::<String>();
        return match hex.len() {
            3 => Some(format!("#{}", double(&hex))),
            6 => Some(format!("#{hex}")),
            4 if hex.ends_with('f') => Some(format!("#{}", double(&hex[..3]))),
            8 if &hex[6..] >= "e0" => Some(format!("#{}", &hex[..6])),
            _ => None,
        };
    }
    for (name, hsl) in [("rgb", false), ("hsl", true)] {
        let Some(start) = v.find(name) else { continue };
        let inner = v[start..].split_once('(')?.1.split(')').next()?;
        let n: Vec<f64> = inner
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .map(|p| {
                let percent = p.ends_with('%');
                let n: f64 = p.trim_end_matches(['%', 'd', 'e', 'g']).parse().ok()?;
                Some(if percent { n / 100.0 } else { n })
            })
            .collect::<Option<_>>()?;
        if n.len() < 3 || n.get(3).is_some_and(|a| *a < 0.88) {
            return None;
        }
        let rgb = if hsl {
            from_hsl(n[0], n[1], n[2])
        } else {
            let whole = !inner.contains('%');
            [n[0], n[1], n[2]].map(|c| if whole { c / 255.0 } else { c })
        };
        let [r, g, b] = rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        return Some(format!("#{r:02x}{g:02x}{b:02x}"));
    }
    let hex = match v.split_whitespace().next()? {
        "white" => "#ffffff",
        "black" => "#000000",
        "red" => "#ff0000",
        "blue" => "#0000ff",
        "yellow" => "#ffff00",
        "lime" => "#00ff00",
        "green" => "#008000",
        "orange" => "#ffa500",
        "pink" => "#ffc0cb",
        "magenta" | "fuchsia" => "#ff00ff",
        "cyan" | "aqua" => "#00ffff",
        "purple" => "#800080",
        "tomato" => "#ff6347",
        "gold" => "#ffd700",
        "hotpink" => "#ff69b4",
        _ => return None,
    };
    Some(hex.into())
}

fn from_hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

/// Colourful enough to be remembered: neither grey nor nearly white or black.
fn vivid(hex: &str) -> bool {
    let c = |i: usize| {
        hex.get(i..i + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
    };
    let (Some(r), Some(g), Some(b)) = (c(1), c(3), c(5)) else {
        return false;
    };
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    max - min >= 60
}

// The mark

/// Longest side of a stored mark: sharp at 36 px height on dense screens.
const MARK_WIDTH: u32 = 640;
const MARK_HEIGHT: u32 = 200;

/// Turns a logo into a mask. `None` if it is not a mark on a plain or transparent ground.
fn mark(bytes: &[u8]) -> Option<Mark> {
    let picture = decode(bytes)?;
    let mask = mask(&picture)?;
    let (w, h) = mask.dimensions();
    // Crop to what is printed.
    let printed = |x: u32, y: u32| mask.get_pixel(x, y)[1] > 40;
    let left = (0..w).find(|x| (0..h).any(|y| printed(*x, y)))?;
    let right = (0..w).rfind(|x| (0..h).any(|y| printed(*x, y)))?;
    let top = (0..h).find(|y| (0..w).any(|x| printed(x, *y)))?;
    let bottom = (0..h).rfind(|y| (0..w).any(|x| printed(x, *y)))?;
    let (cw, ch) = (right - left + 1, bottom - top + 1);
    let ratio = f64::from(cw) / f64::from(ch);
    if cw < 16 || ch < 12 || !(0.4..=12.0).contains(&ratio) {
        return None;
    }
    let cut = image::imageops::crop_imm(&mask, left, top, cw, ch).to_image();
    let ink: u64 = cut.pixels().map(|p| u64::from(p[1])).sum();
    let share = ink as f64 / (255.0 * f64::from(cw) * f64::from(ch));
    // A full block is a photo or a tile, a trace is a spacer.
    if !(0.03..=0.88).contains(&share) {
        return None;
    }
    let small = if cw > MARK_WIDTH || ch > MARK_HEIGHT {
        DynamicImage::ImageLumaA8(cut).resize(
            MARK_WIDTH,
            MARK_HEIGHT,
            image::imageops::FilterType::Triangle,
        )
    } else {
        DynamicImage::ImageLumaA8(cut)
    };
    let mut png = Vec::new();
    small
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(Mark { png, ratio })
}

fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(1000)]);
    if start.contains("<svg") {
        return draw(bytes);
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4000);
    limits.max_image_height = Some(4000);
    limits.max_alloc = Some(80 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()
}

fn draw(svg: &[u8]) -> Option<DynamicImage> {
    let mut options = resvg::usvg::Options::default();
    // A drawing must not load anything, neither from here nor from the web.
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = resvg::usvg::Tree::from_data(svg, &options).ok()?;
    let size = tree.size();
    let scale = (900.0 / size.width()).min(400.0 / size.height());
    let (w, h) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut map = resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
    let by = resvg::tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, by, &mut map.as_mut());
    let raw = map
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    image::RgbaImage::from_raw(map.width(), map.height(), raw).map(DynamicImage::ImageRgba8)
}

/// What is printed becomes opaque, the ground transparent.
fn mask(picture: &DynamicImage) -> Option<GrayAlphaImage> {
    let (w, h) = picture.dimensions();
    let rgba = picture.to_rgba8();
    let clear = rgba.pixels().filter(|p| p[3] < 30).count();
    let share = clear as f64 / f64::from(w * h);
    if share > 0.08 {
        return Some(GrayAlphaImage::from_fn(w, h, |x, y| {
            LumaA([0, rgba.get_pixel(x, y)[3]])
        }));
    }
    // No transparency: the four corners tell the ground, if they agree.
    let corners =
        [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].map(|(x, y)| *rgba.get_pixel(x, y));
    let distance = |a: &image::Rgba<u8>, b: &image::Rgba<u8>| -> u32 {
        (0..3)
            .map(|i| u32::from(a[i].abs_diff(b[i])))
            .max()
            .unwrap_or(0)
    };
    if corners.iter().any(|c| distance(c, &corners[0]) > 24) {
        return None;
    }
    let ground = corners[0];
    let farthest = rgba.pixels().map(|p| distance(p, &ground)).max()?.max(1);
    if farthest < 60 {
        return None;
    }
    Some(GrayAlphaImage::from_fn(w, h, |x, y| {
        let d = distance(rgba.get_pixel(x, y), &ground);
        // Steep, so that second colours are printed too and compression noise is not.
        let a = (d.saturating_sub(16) * 255 * 2 / farthest).min(255);
        LumaA([0, a as u8])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(css: &str) -> (String, String, Face) {
        let s = judge(css, None);
        (
            s.paper.unwrap_or_default(),
            s.ink.unwrap_or_default(),
            s.face,
        )
    }

    #[test]
    fn a_dark_club_keeps_its_night() {
        let css = r#"/* v1 {} */ :root{--bg:#0b0b0b;--neon:rgb(182 255 156)}
            @import url("x.css");
            body{background:var(--bg);color:#eee;font-family:"Space Mono",monospace}
            @media (min-width:600px){.nav a{color:var(--neon)} h1{font-family:'Space Mono'}}
            .error{background:#ff0000}"#;
        assert_eq!(look(css), ("#0b0b0b".into(), "#b6ff9c".into(), Face::Mono));
    }

    #[test]
    fn a_white_theatre_is_known_by_its_red() {
        let css = "body{background:#fff;color:#111;font-family:Helvetica,sans-serif}
            h1,h2{font-family:Playfair Display,serif} .btn{background-color:#b3001b;color:#fff}
            a{color:#B3001B} .has-pale-pink{background:#f78da7}";
        assert_eq!(look(css), ("#b3001b".into(), "#ffffff".into(), Face::Serif));
    }

    #[test]
    fn says_nothing_about_nothing() {
        assert_eq!(judge("", None), Style::default());
        assert_eq!(judge("{}{{;:}}}@media{", None), Style::default());
        let own = judge("", Some("#ff9fc6"));
        assert_eq!(own.paper.as_deref(), Some("#ff9fc6"));
    }

    #[test]
    fn colours_in_every_spelling() {
        for (css, hex) in [
            ("#FFF", Some("#ffffff")),
            ("rgba(255, 0, 0, 1)", Some("#ff0000")),
            ("rgba(255,0,0,.2)", None),
            ("hsl(120deg 100% 25%)", Some("#008000")),
            ("#12345600", None),
            ("linear-gradient(#fff,#000)", None),
            ("inherit", None),
        ] {
            assert_eq!(colour(css).as_deref(), hex, "{css}");
        }
    }

    #[test]
    fn marks_become_masks() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 60"><path fill="#c00" d="M20 10h60v40H20z"/><circle cx="140" cy="30" r="20"/></svg>"##;
        let m = mark(svg).unwrap();
        assert!((m.ratio - 3.5).abs() < 0.1, "{}", m.ratio);

        // A logo on white, without transparency.
        let on_white = image::RgbImage::from_fn(200, 100, |x, y| {
            let on = (40..160).contains(&x) && (30..70).contains(&y) && (x / 10) % 2 == 0;
            image::Rgb(if on { [20, 30, 160] } else { [255, 255, 255] })
        });
        let mut png = Vec::new();
        on_white
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        let m = mark(&png).unwrap();
        assert!((m.ratio - 2.75).abs() < 0.1, "{}", m.ratio);
        let made = image::load_from_memory(&m.png).unwrap().to_rgba8();
        assert_eq!(
            (made.get_pixel(2, 5)[3], made.get_pixel(15, 5)[3]),
            (255, 0)
        );

        // A photo is not a mark.
        let photo = image::RgbImage::from_fn(90, 60, |x, y| {
            image::Rgb([(x * 2) as u8, (y * 4) as u8, 90])
        });
        let mut png = Vec::new();
        photo
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        assert_eq!(mark(&png), None);
        assert_eq!(mark(b"<svg"), None);
    }
}
