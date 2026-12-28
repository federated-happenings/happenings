//! Plugin interfaces for Happenings.
//!
//! There are three plugin kinds: sources, enrichment and outputs. Every plugin ships a manifest
//! that declares what it reads, writes, needs and shows; the core enforces it.

use chrono_tz::Tz;
use happenings_core::EventCandidate;
use serde::Deserialize;
use std::collections::BTreeMap;

/// The kinds of plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    Source,
    Enrichment,
    Output,
}

/// What a plugin declares before installation, parsed from `manifest.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub plugin: PluginInfo,
    #[serde(default)]
    pub reads: Reads,
    pub writes: Option<Writes>,
    #[serde(default)]
    pub needs: Needs,
    #[serde(default)]
    pub sharing: Option<Sharing>,
    #[serde(default)]
    pub panels: Vec<Panel>,
    /// The plugin may have the instance's language model asked about an event.
    pub model: Option<Asks>,
    /// Name → outline of a pictogram on a 24px grid, as in the `d` of an SVG path.
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PluginInfo {
    /// Lower case letters, digits and hyphens.
    pub name: String,
    /// What people read. The name, if missing.
    pub title: Option<String>,
    pub description: Option<String>,
    pub version: String,
    pub kind: PluginKind,
    /// Version of the interface between plugin and host.
    #[serde(default = "first")]
    pub api: u32,
    /// Where the source code is.
    pub source: Option<String>,
}

fn first() -> u32 {
    1
}

/// Fields of an event a plugin may ask for.
pub const FIELDS: [&str; 8] = [
    "title",
    "description",
    "type",
    "venue",
    "city",
    "artists",
    "price",
    "start",
];

/// Event fields and types the plugin may read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Reads {
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub types: Vec<String>,
}

/// Annotation namespace the plugin writes to.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Writes {
    pub namespace: String,
    pub schema: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Needs {
    /// LLM role, e.g. `extraction`.
    pub llm_role: Option<String>,
    #[serde(default)]
    pub network: bool,
}

/// A question for the language model, the same for every event. It stands in the manifest so
/// that people can read it before they install the plugin (ADR 0047).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asks {
    /// What the model shall do. The fields of the event follow by themselves.
    pub question: String,
    /// JSON schema of the answer, an object.
    pub answer: String,
}

impl Asks {
    /// The schema, if it is one we can use.
    pub fn schema(&self) -> Option<serde_json::Value> {
        let schema: serde_json::Value = serde_json::from_str(&self.answer).ok()?;
        (schema["type"] == "object").then_some(schema)
    }
}

/// A summary of the plugin's own tags. The app counts and draws it, the plugin never learns
/// what came out (ADR 0045).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    pub about: About,
    /// What people read above it.
    pub title: String,
    /// One sentence that explains it.
    #[serde(default)]
    pub text: String,
}

/// Whose events a panel sums up, which also says where it hangs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum About {
    /// Those somebody said yes to. Only they see it.
    Person,
    /// Those at a venue.
    Venue,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Sharing {
    pub default: String,
}

/// Error returned by plugins.
#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("manifest: {0}")]
    Manifest(String),
    #[error("cannot read this input: {0}")]
    Input(String),
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, PluginError> {
        let m: Manifest = toml::from_str(text).map_err(|e| PluginError::Manifest(e.to_string()))?;
        if m.plugin.kind == PluginKind::Enrichment && m.writes.is_none() {
            return Err(PluginError::Manifest(
                "an enrichment plugin must declare its [writes] namespace".into(),
            ));
        }
        Ok(m)
    }

    pub fn title(&self) -> &str {
        self.plugin.title.as_deref().unwrap_or(&self.plugin.name)
    }

    /// Can this version of happenings run it as an installed plugin?
    pub fn check(&self) -> Result<(), PluginError> {
        let refuse = |text: &str| Err(PluginError::Manifest(text.into()));
        let plain = |s: &str| {
            (1..=40).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        };
        let p = &self.plugin;
        if p.kind != PluginKind::Enrichment || p.api != 1 {
            return refuse("this version runs enrichment plugins with api = 1 only");
        }
        if self.needs.network || self.needs.llm_role.is_some() {
            return refuse("installed plugins have no network; for the model there is [model]");
        }
        if let Some(asks) = &self.model {
            let long = |s: &str| s.trim().is_empty() || s.chars().count() > 4000;
            if long(&asks.question) || long(&asks.answer) || asks.schema().is_none() {
                return refuse("[model] needs a question and a JSON schema, at most 4000 each");
            }
        }
        if !plain(&p.name) || !self.writes.as_ref().is_some_and(|w| plain(&w.namespace)) {
            return refuse("name and namespace need a-z, 0-9 and hyphens, at most 40");
        }
        if p.version.is_empty() || p.version.len() > 20 || self.title().chars().count() > 40 {
            return refuse("version or title is missing or too long");
        }
        if self.icons.len() > 32 || !self.icons.values().all(|d| is_outline(d)) {
            return refuse("up to 32 icons, each the d of an SVG path of at most 2000 characters");
        }
        for (i, panel) in self.panels.iter().enumerate() {
            let title = panel.title.trim().chars().count();
            if !(1..=40).contains(&title) || panel.text.chars().count() > 160 {
                return refuse("a panel needs a title of at most 40 and a text of at most 160");
            }
            if self.panels[..i].iter().any(|p| p.about == panel.about) {
                return refuse("there can be one panel about a person and one about a venue");
            }
        }
        match self
            .reads
            .fields
            .iter()
            .find(|f| !FIELDS.contains(&f.as_str()))
        {
            Some(f) => refuse(&format!("there is no field {f}")),
            None => Ok(()),
        }
    }
}

/// Only the letters and numbers of a path, so nothing else can hide in it.
fn is_outline(d: &str) -> bool {
    let known = |c: char| c.is_ascii_digit() || " .,-MmLlHhVvCcSsQqTtAaZz\n".contains(c);
    d.len() <= 2000 && d.trim_start().starts_with(['M', 'm']) && d.chars().all(known)
}

/// What an extractor needs to know about the input it reads.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    /// Address the input came from.
    pub source: &'a str,
    /// Time zone for dates that name none.
    pub tz: Tz,
}

/// Turns raw input from a channel (a feed, a page) into event candidates.
pub trait Extractor: Send + Sync {
    /// Short identifier, e.g. `ical`, `jsonld`, `recipe`, `llm`.
    fn id(&self) -> &'static str;

    fn extract(&self, cx: Context<'_>, raw: &str) -> Result<Vec<EventCandidate>, PluginError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SDG: &str = r#"
        [plugin]
        name = "sdg-check"
        version = "0.1.0"
        kind = "enrichment"
        [reads]
        fields = ["title", "description", "venue"]
        [writes]
        namespace = "sdg"
        [needs]
        llm_role = "extraction"
    "#;

    #[test]
    fn reads_the_manifest_from_the_architecture_docs() {
        let m = Manifest::parse(SDG).unwrap();
        assert_eq!(m.writes.unwrap().namespace, "sdg");
        assert!(!m.needs.network);
    }

    #[test]
    fn panels_are_few_and_short() {
        let sdg = SDG.replace("llm_role = \"extraction\"", "");
        let with = |panels: &str| Manifest::parse(&format!("{sdg}\n{panels}"));
        let person = "[[panels]]\nabout = \"person\"\ntitle = \"Dein Profil\"\n";
        let venue = "[[panels]]\nabout = \"venue\"\ntitle = \"Schwerpunkte\"\n";
        let both = with(&format!("{person}{venue}")).unwrap();
        assert!(both.check().is_ok() && both.panels[1].about == About::Venue);
        assert!(with(&format!("{person}{person}")).unwrap().check().is_err());
        let long = person.replace("Dein Profil", &"a".repeat(41));
        assert!(with(&long).unwrap().check().is_err());
        assert!(with(&person.replace("person", "peer")).is_err());
        assert!(with(&format!("{person}html = \"<b>\"\n")).is_err());
    }

    #[test]
    fn a_question_needs_words_and_a_schema() {
        let sdg = SDG.replace("llm_role = \"extraction\"", "");
        let with = |question: &str, answer: &str| {
            let text = format!("{sdg}\n[model]\nquestion = '{question}'\nanswer = '{answer}'");
            Manifest::parse(&text).unwrap().check()
        };
        assert!(with("Welche Ziele?", r#"{"type":"object"}"#).is_ok());
        assert!(with(" ", r#"{"type":"object"}"#).is_err());
        assert!(with(&"a".repeat(4001), r#"{"type":"object"}"#).is_err());
        assert!(with("Welche Ziele?", r#"{"type":"array"}"#).is_err());
        assert!(with("Welche Ziele?", "{").is_err());
    }

    #[test]
    fn icons_are_outlines_and_nothing_else() {
        let sdg = SDG.replace("llm_role = \"extraction\"", "");
        let with = |d: &str| {
            let text = format!("{sdg}\n[icons]\nblatt = '{d}'");
            Manifest::parse(&text).unwrap().check()
        };
        assert!(with("M12 2a10 10 0 1 0 .1 0zM4,4L-2 8.5Z").is_ok());
        for bad in ["", "12 2", "M1 1\"/><script>", "M1 1 url(x)", "M1 1&quot;"] {
            assert!(with(bad).is_err(), "{bad}");
        }
        assert!(with(&format!("M{}", "1 ".repeat(1000))).is_err());
    }

    #[test]
    fn refuses_enrichment_without_a_namespace() {
        let text = SDG.replace("[writes]\n        namespace = \"sdg\"", "");
        assert!(Manifest::parse(&text).is_err());
    }
}
