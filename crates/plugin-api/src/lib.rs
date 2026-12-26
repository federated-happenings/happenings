//! Plugin interfaces for Happenings.
//!
//! There are four plugin kinds: sources, enrichment, UI and outputs. Every plugin
//! ships a manifest that declares what it reads, writes and needs; the core enforces it.

use chrono_tz::Tz;
use happenings_core::EventCandidate;
use serde::Deserialize;

/// The four kinds of plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    Source,
    Enrichment,
    Ui,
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
            return refuse("installed plugins have no network and no language model");
        }
        if !plain(&p.name) || !self.writes.as_ref().is_some_and(|w| plain(&w.namespace)) {
            return refuse("name and namespace need a-z, 0-9 and hyphens, at most 40");
        }
        if p.version.is_empty() || p.version.len() > 20 || self.title().chars().count() > 40 {
            return refuse("version or title is missing or too long");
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
    fn refuses_enrichment_without_a_namespace() {
        let text = SDG.replace("[writes]\n        namespace = \"sdg\"", "");
        assert!(Manifest::parse(&text).is_err());
    }
}
