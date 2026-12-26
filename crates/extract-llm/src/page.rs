//! A web page as short text: what people read, and numbered links.

use scraper::{ElementRef, Html, Node};
use url::Url;

#[derive(Debug, Clone)]
pub struct Page {
    pub url: Url,
    pub text: String,
    pub links: Vec<Url>,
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
        };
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
        if let ("img", Some(alt)) = (name, e.value().attr("alt")) {
            self.words(alt);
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
