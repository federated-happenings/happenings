//! A web page as short text: what people read, and numbered links.

use crate::answer::tokens;
use scraper::{ElementRef, Html, Node, Selector};
use url::Url;

#[derive(Debug, Clone)]
pub struct Page {
    pub url: Url,
    pub text: String,
    pub links: Vec<Url>,
    /// Pictures with what their name and description say, in lower case.
    pub pictures: Vec<(Url, String)>,
    /// The one the page shows when it is shared.
    pub cover: Option<Url>,
    /// What the page says about itself where it is linked.
    pub summary: Option<String>,
    /// It asks not to be shown with a picture.
    pub no_preview: bool,
}

/// So many pictures of one page are looked at.
const MOST_PICTURES: usize = 4;
/// German and English, by their first letters.
const MONTHS: [&[&str]; 12] = [
    &["jan"],
    &["feb"],
    &["mär", "maer", "mrz", "mar"],
    &["apr"],
    &["mai", "may"],
    &["jun"],
    &["jul"],
    &["aug"],
    &["sep"],
    &["okt", "oct"],
    &["nov"],
    &["dez", "dec"],
];
const PROGRAMME: [&str; 12] = [
    "programm",
    "übersicht",
    "uebersicht",
    "ubersicht",
    "overview",
    "kalender",
    "calendar",
    "spielplan",
    "flyer",
    "termine",
    "veranstaltung",
    "monat",
];
const NO_PROGRAMME: [&str; 8] = [
    "logo", "icon", "sponsor", "avatar", "portrait", "banner", ".svg", ".gif",
];

fn month(word: &str) -> Option<usize> {
    MONTHS
        .iter()
        .position(|names| names.iter().any(|n| word.starts_with(n)))
}

const SKIP: [&str; 10] = [
    "script", "style", "noscript", "svg", "template", "iframe", "select", "form", "head", "video",
];
const INLINE: [&str; 14] = [
    "a", "b", "strong", "i", "em", "span", "small", "time", "abbr", "sup", "sub", "mark", "u",
    "label",
];

impl Page {
    pub fn of(url: Url, html: &str) -> Page {
        let doc = Html::parse_document(html);
        let mut p = Page {
            url,
            text: String::new(),
            links: Vec::new(),
            pictures: Vec::new(),
            cover: None,
            summary: None,
            no_preview: false,
        };
        p.cover = Selector::parse("meta[property='og:image']")
            .ok()
            .and_then(|s| doc.select(&s).next()?.value().attr("content"))
            .and_then(|a| p.url.join(a.trim()).ok())
            .filter(|u| matches!(u.scheme(), "http" | "https"));
        let says = |which: &str| {
            let found = Selector::parse(which).ok()?;
            let text = doc.select(&found).next()?.value().attr("content")?;
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            (!text.is_empty()).then_some(text)
        };
        p.summary =
            says("meta[property='og:description']").or_else(|| says("meta[name='description']"));
        p.no_preview = says("meta[name='robots']").is_some_and(|r| {
            let r = r.to_lowercase().replace(' ', "");
            r.contains("noimageindex") || r.contains("max-image-preview:none")
        });
        p.walk(doc.root_element());
        let mut out = String::new();
        let mut last = "";
        for line in p.text.lines() {
            let line = line.trim();
            // Menus are often on a page twice, for phones and for desks.
            if line.is_empty() || line == last {
                continue;
            }
            out.push_str(line);
            out.push('\n');
            last = line;
        }
        p.text = out;
        p
    }

    fn walk(&mut self, e: ElementRef) {
        let name = e.value().name();
        if SKIP.contains(&name) || e.value().attr("hidden").is_some() {
            return;
        }
        let block = !INLINE.contains(&name);
        if block {
            self.line();
        }
        for child in e.children() {
            match child.value() {
                Node::Text(t) => self.words(t),
                Node::Element(_) => {
                    if let Some(c) = ElementRef::wrap(child) {
                        self.walk(c);
                    }
                }
                _ => {}
            }
        }
        // "Morgen" may be all a reader sees; the machine-readable date says more.
        if let ("time", Some(t)) = (name, e.value().attr("datetime")) {
            self.words(&format!(" ({t}) "));
        }
        if name == "img" {
            let alt = e.value().attr("alt").unwrap_or_default();
            self.words(alt);
            self.picture(e, alt);
        }
        if let ("a", Some(href)) = (name, e.value().attr("href")) {
            if let Some(n) = self.link(href) {
                self.words(&format!(" [{n}] "));
            }
        }
        if block {
            self.line();
        }
    }

    fn picture(&mut self, e: ElementRef, alt: &str) {
        let attr = |n: &str| e.value().attr(n).map(str::trim).filter(|v| !v.is_empty());
        // The largest is the last one in most lists, and the plain address may be a tiny
        // stand-in until a script loads the rest.
        let set = attr("srcset")
            .or(attr("data-srcset"))
            .and_then(|s| s.split(", ").last())
            .and_then(|s| s.split_whitespace().next());
        let Some(url) = set
            .or(attr("data-src"))
            .or(attr("src"))
            .and_then(|s| self.url.join(s).ok())
            .filter(|u| matches!(u.scheme(), "http" | "https"))
        else {
            return;
        };
        let bytes = url::form_urlencoded::parse(url.path().as_bytes())
            .map(|(k, _)| k.into_owned())
            .collect::<String>();
        let file = bytes.rsplit('/').next().unwrap_or_default();
        let name = format!("{file} {alt}").to_lowercase();
        if !self.pictures.iter().any(|(u, _)| *u == url) {
            self.pictures.push((url, name));
        }
    }

    /// Are there dates in the text? Without them a programme may be in the pictures.
    pub fn dated(&self) -> bool {
        let words: Vec<&str> = self.text.split_whitespace().collect();
        let number = |w: &str, max: u32| {
            let w = w.trim_end_matches([',', '.']);
            w.len() <= 2 && w.parse::<u32>().is_ok_and(|n| (1..=max).contains(&n))
        };
        let mut found = 0;
        for (i, w) in words.iter().enumerate() {
            let mut parts = w.split(['.', '/']);
            let both = parts.next().is_some_and(|d| number(d, 31))
                && parts.next().is_some_and(|m| number(m, 12));
            let iso = w.trim_matches(['(', ')']).get(..10);
            let iso = iso.is_some_and(|d| d.parse::<chrono::NaiveDate>().is_ok());
            let next = words.get(i + 1).map(|w| w.to_lowercase());
            let named = number(w, 31) && next.as_deref().and_then(month).is_some();
            found += usize::from(both || iso || named);
        }
        found >= 2
    }

    /// Pictures that look like a programme of this month or the next, the likeliest first.
    /// `sure`: people say it is in pictures, so any will do.
    pub fn programme(&self, today: chrono::NaiveDate, sure: bool) -> Vec<Url> {
        use chrono::Datelike;
        let now = today.month0() as usize;
        let mut rated: Vec<(i32, &Url)> = self
            .pictures
            .iter()
            .filter(|(_, name)| !NO_PROGRAMME.iter().any(|w| name.contains(w)))
            .filter_map(|(url, name)| {
                let months: Vec<usize> = name
                    .split(|c: char| !c.is_alphabetic())
                    .filter_map(month)
                    .collect();
                let points = if months.contains(&now) {
                    4
                } else if months.contains(&((now + 1) % 12)) {
                    3
                } else if months.is_empty() {
                    0
                } else {
                    // Last summer's programme.
                    return None;
                };
                let named = PROGRAMME.iter().any(|w| name.contains(w));
                let points = points + if named { 2 } else { 0 };
                (points > 1 || sure).then_some((points, url))
            })
            .collect();
        rated.sort_by_key(|(points, _)| -points);
        rated
            .into_iter()
            .take(MOST_PICTURES)
            .map(|(_, u)| u.clone())
            .collect()
    }

    /// Pictures that may be the poster of the event this page is about, the likeliest first.
    pub fn posters(&self, title: &str) -> Vec<Url> {
        let title = title.to_lowercase();
        let words: Vec<&str> = title
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() > 3)
            .collect();
        let named = |name: &str| {
            ["plakat", "poster", "flyer"]
                .iter()
                .chain(&words)
                .any(|w| name.contains(w))
        };
        let fit = |name: &str| !NO_PROGRAMME.iter().any(|w| name.contains(w));
        let cover = self.cover.iter().filter(|u| fit(&u.path().to_lowercase()));
        let (first, rest): (Vec<_>, Vec<_>) = self
            .pictures
            .iter()
            .filter(|(_, name)| fit(name))
            .partition(|(_, name)| named(name));
        let mut out: Vec<Url> = Vec::new();
        for u in first
            .iter()
            .map(|p| &p.0)
            .chain(cover)
            .chain(rest.iter().map(|p| &p.0))
        {
            if !out.contains(u) && out.len() < MOST_PICTURES {
                out.push(u.clone());
            }
        }
        out
    }

    /// The picture the page offers for links to it, unless it is only a logo.
    pub fn preview(&self) -> Option<&Url> {
        let cover = self.cover.as_ref().filter(|_| !self.no_preview)?;
        let name = cover.path().to_lowercase();
        let plain = ["logo", "favicon", "placeholder"]
            .iter()
            .any(|w| name.contains(w));
        (!plain).then_some(cover)
    }

    /// The first sentences about what the page shows: its own summary, or the paragraphs that
    /// begin with it if they say more. Works without a model.
    pub fn intro(&self) -> Option<String> {
        const PARAGRAPH: usize = 80;
        const MOST: usize = 900;
        let summary = self.summary.as_deref()?;
        let known = tokens(summary);
        let plain = |line: &str| {
            let words = line.split_whitespace();
            let link = |w: &&str| w.starts_with('[') && w.ends_with(']');
            words.filter(|w| !link(w)).collect::<Vec<_>>().join(" ")
        };
        let lines: Vec<String> = self.text.lines().map(plain).collect();
        let first = lines.iter().position(|l| {
            let there = tokens(l);
            let same = known.iter().filter(|w| there.contains(*w)).count();
            l.chars().count() >= PARAGRAPH && same * 10 >= known.len() * 6
        });
        let mut text = String::new();
        for l in lines.iter().skip(first.unwrap_or(lines.len())).take(3) {
            let size = l.chars().count();
            let full = !text.is_empty() && text.chars().count() + size > MOST;
            if size < PARAGRAPH || full {
                break;
            }
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(l);
        }
        if text.chars().count() <= summary.chars().count() {
            text = summary.to_owned();
        }
        let text: String = text.chars().take(2000).collect();
        (text.chars().count() >= 40).then_some(text)
    }

    fn link(&mut self, href: &str) -> Option<usize> {
        let mut url = self.url.join(href).ok()?;
        url.set_fragment(None);
        if !matches!(url.scheme(), "http" | "https") || url == self.url {
            return None;
        }
        let known = self.links.iter().position(|l| *l == url);
        Some(known.unwrap_or_else(|| {
            self.links.push(url);
            self.links.len() - 1
        }))
    }

    fn line(&mut self) {
        if !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    fn words(&mut self, t: &str) {
        if t.starts_with(char::is_whitespace) && !self.text.ends_with([' ', '\n']) {
            self.text.push(' ');
        }
        let words = t.split_whitespace().collect::<Vec<_>>().join(" ");
        self.text.push_str(&words);
        if !words.is_empty() && t.ends_with(char::is_whitespace) {
            self.text.push(' ');
        }
    }

    /// Pieces of at most `max` characters, cut between lines. A few lines are repeated, so
    /// that an event on the cut keeps its date.
    pub fn pieces(&self, max: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut piece: Vec<&str> = Vec::new();
        let mut size = 0;
        for line in self.text.lines() {
            if size + line.len() > max && !piece.is_empty() {
                out.push(piece.join("\n"));
                piece = piece.split_off(piece.len().saturating_sub(4));
                size = piece.iter().map(|l| l.len()).sum();
            }
            piece.push(line);
            size += line.len() + 1;
        }
        if !piece.is_empty() {
            out.push(piece.join("\n"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(html: &str) -> Page {
        Page::of(Url::parse("https://haus.example/a").unwrap(), html)
    }

    #[test]
    fn a_page_introduces_itself() {
        let long = "Mit der Ausstellung erkundet das Haus die Bedeutung des Ornaments in der Kunst, von den Anfängen bis heute.";
        let html = format!(
            r#"<head><meta property="og:description" content="Die Ausstellung erkundet die Bedeutung des Ornaments in der Kunst.">
            <meta property="og:image" content="/bild.webp"></head>
            <p>Über die Feiertage gelten andere Öffnungszeiten, bitte beachten Sie die Hinweise an der Kasse des Hauses.</p>
            <h1>Schön</h1><p>{long} <a href="/mehr">Mehr</a></p><p>Kurz</p>"#
        );
        let p = page(&html);
        assert_eq!(p.intro().unwrap(), format!("{long} Mehr"));
        assert_eq!(p.preview().unwrap().path(), "/bild.webp");
        // Nothing on the page belongs to the summary: it stands for itself.
        let p = page(
            r#"<meta name="description" content="Sechzig Stühle aus dem Sperrmüll, repariert von Azubis."><p>Do</p>"#,
        );
        assert!(p.intro().unwrap().starts_with("Sechzig Stühle"));
        assert!(page("<p>Nur Text</p>").intro().is_none());
    }

    #[test]
    fn some_pages_want_no_picture() {
        let cover = |file: &str, robots: &str| {
            let html = format!(
                r#"<meta name="robots" content="{robots}"><meta property="og:image" content="/{file}">"#
            );
            page(&html).preview().is_some()
        };
        assert!(cover("macke.jpg", "index, max-image-preview:large"));
        assert!(!cover("macke.jpg", "index, max-image-preview: none"));
        assert!(!cover("haus-logo.png", ""));
    }
}
