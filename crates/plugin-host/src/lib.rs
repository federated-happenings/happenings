//! Runs plugins (ADR 0023).
//!
//! A plugin is one WebAssembly module with its manifest inside. It gets the fields of an event
//! it asked for and may answer with a note, or have us ask the language model the question from
//! its manifest and run it again with the answer (ADR 0047). It has no imports: no network, no files, no clock,
//! no other events. Memory and work are limited, and every event gets a fresh instance, so
//! nothing is carried from one to the next.

use happenings_plugin_api::{Manifest, PluginError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wasmi::{
    Config, EnforcedLimits, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder,
};

pub const MAX_MODULE: usize = 2 * 1024 * 1024;
const MAX_MEMORY: usize = 16 * 1024 * 1024;
/// Roughly half a second on a small server.
const FUEL: u64 = 100_000_000;
const MAX_FIELD: usize = 8000;
const MAX_ANSWER: usize = 16 * 1024;
/// Of a language model, before the plugin gets it.
const MAX_REPLY: usize = 16 * 1024;
const MAX_TEXT: usize = 280;
const MAX_TAGS: usize = 8;
/// Characters on a badge. One of them fits on the smallest sheet.
const MAX_BADGE: usize = 20;
const SECTION: &str = "happenings";

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("Das ist kein Plugin für happenings")]
    NoPlugin,
    #[error("Das Plugin ist größer als 2 MB")]
    TooBig,
    #[error("Das Plugin verlangt Zugriff nach draußen ({0}). Den gibt es nicht")]
    Imports(String),
    #[error("Das Plugin lässt sich nicht laden: {0}")]
    Load(String),
    #[error(transparent)]
    Manifest(#[from] PluginError),
    #[error("Das Plugin ist abgestürzt oder hat zu viel gerechnet")]
    Crash,
    #[error("Das Plugin hat unverständlich geantwortet")]
    Answer,
    #[error("Das Sprachmodell hat dem Plugin unverständlich geantwortet")]
    Reply,
}

/// What plugins can learn about an event. Everything is text, and empty if unknown.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Event {
    pub title: String,
    pub description: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub venue: String,
    pub city: String,
    /// Separated by commas.
    pub artists: String,
    pub price: String,
    /// Local time, `2027-01-16T20:00`.
    pub start: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// One sentence for people.
    pub text: String,
    #[serde(default)]
    pub tags: Vec<Tag>,
    /// For the sheet and the row of the event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<Badge>,
}

/// A word or two with a pictogram.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Badge {
    /// Name of one of the icons in the manifest, or empty.
    #[serde(default)]
    pub icon: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    /// `<namespace>:<value>`
    pub id: String,
    pub label: String,
}

/// What a plugin makes of an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Note(Note),
    Nothing,
    /// It wants to know what the language model says first.
    Ask,
}

pub struct Plugin {
    pub manifest: Manifest,
    module: Module,
    fuel: u64,
}

fn engine() -> Engine {
    let mut c = Config::default();
    c.consume_fuel(true)
        .enforced_limits(EnforcedLimits::strict())
        .set_max_recursion_depth(500);
    Engine::new(&c)
}

impl Plugin {
    pub fn load(bytes: &[u8]) -> Result<Plugin, HostError> {
        if bytes.len() > MAX_MODULE {
            return Err(HostError::TooBig);
        }
        if !bytes.starts_with(b"\0asm") {
            return Err(HostError::NoPlugin);
        }
        let module = Module::new(&engine(), bytes).map_err(|e| HostError::Load(e.to_string()))?;
        if let Some(i) = module.imports().next() {
            let name: String = format!("{}.{}", i.module(), i.name());
            return Err(HostError::Imports(name.chars().take(80).collect()));
        }
        let manifest = module
            .custom_sections()
            .find(|s| s.name() == SECTION)
            .and_then(|s| String::from_utf8(s.data().to_vec()).ok())
            .ok_or(HostError::NoPlugin)?;
        let manifest = Manifest::parse(&manifest)?;
        manifest.check()?;
        Ok(Plugin {
            manifest,
            module,
            fuel: FUEL,
        })
    }

    /// What the plugin is handed for this event: only the fields it declared. The same input
    /// gives the same answer, so nobody has to ask twice.
    ///
    /// `model`: there is a language model. Only plugins with a question learn that.
    pub fn input(&self, event: &Event, model: bool) -> String {
        let mut all = serde_json::to_value(event).unwrap_or_default();
        if let Some(fields) = all.as_object_mut() {
            fields.retain(|k, _| self.manifest.reads.fields.contains(k));
            for v in fields.values_mut() {
                if let Some(s) = v.as_str().filter(|s| s.len() > MAX_FIELD) {
                    *v = s.chars().take(MAX_FIELD).collect::<String>().into();
                }
            }
        }
        let mut input = serde_json::json!({ "api": 1, "event": all });
        if self.manifest.model.is_some() {
            input["model"] = model.into();
        }
        input.to_string()
    }

    /// The same input with what the language model said to it.
    pub fn answered(input: &str, reply: &str) -> Result<String, HostError> {
        let parsed = |s: &str| serde_json::from_str::<Value>(s).map_err(|_| HostError::Reply);
        if reply.len() > MAX_REPLY {
            return Err(HostError::Reply);
        }
        // Some wrap it into a sentence or a block of code.
        let (from, to) = (reply.find('{'), reply.rfind('}'));
        let (from, to) = from.zip(to).ok_or(HostError::Reply)?;
        let reply = reply.get(from..=to).ok_or(HostError::Reply)?;
        let mut input = parsed(input)?;
        input["answer"] = parsed(reply)?;
        Ok(input.to_string())
    }

    pub fn run(&self, input: &str) -> Result<Said, HostError> {
        let crash = |_| HostError::Crash;
        let limits: StoreLimits = StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY)
            .memories(1)
            .instances(1)
            .tables(4)
            .table_elements(10_000)
            .build();
        let mut store = Store::new(self.module.engine(), limits);
        store.limiter(|l| l);
        store.set_fuel(self.fuel).map_err(crash)?;
        let instance = Linker::new(self.module.engine())
            .instantiate_and_start(&mut store, &self.module)
            .map_err(crash)?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or(HostError::Answer)?;
        let alloc = instance
            .get_typed_func::<i32, i32>(&store, "alloc")
            .map_err(|_| HostError::Answer)?;
        let run = instance
            .get_typed_func::<(i32, i32), i64>(&store, "run")
            .map_err(|_| HostError::Answer)?;

        let size = i32::try_from(input.len()).map_err(|_| HostError::Answer)?;
        let at = alloc.call(&mut store, size).map_err(crash)?;
        memory
            .write(&mut store, at as u32 as usize, input.as_bytes())
            .map_err(|_| HostError::Answer)?;
        let out = run.call(&mut store, (at, size)).map_err(crash)? as u64;
        let (at, size) = ((out >> 32) as usize, (out & 0xffff_ffff) as usize);
        if size > MAX_ANSWER {
            return Err(HostError::Answer);
        }
        let mut bytes = vec![0; size];
        memory
            .read(&store, at, &mut bytes)
            .map_err(|_| HostError::Answer)?;
        let said: Value = serde_json::from_slice(&bytes).map_err(|_| HostError::Answer)?;
        if said["ask"] == true {
            return match self.manifest.model {
                Some(_) => Ok(Said::Ask),
                None => Err(HostError::Answer),
            };
        }
        let note: Option<Note> = serde_json::from_value(said).map_err(|_| HostError::Answer)?;
        let note = note.and_then(|n| self.accept(n));
        Ok(note.map_or(Said::Nothing, Said::Note))
    }

    /// Cuts what does not fit into a band, and tags outside the plugin's own namespace.
    fn accept(&self, n: Note) -> Option<Note> {
        let text = line(&n.text, MAX_TEXT);
        let own = self.manifest.writes.as_ref()?;
        let own = format!("{}:", own.namespace);
        let tags = n
            .tags
            .into_iter()
            .filter(|t| t.id.starts_with(&own) && t.id.len() <= 60)
            .map(|t| Tag {
                label: line(&t.label, 60),
                id: line(&t.id, 60),
            })
            .filter(|t| !t.label.is_empty())
            .take(MAX_TAGS)
            .collect();
        let badge = n.badge.map(|b| Badge {
            icon: match self.manifest.icons.contains_key(&b.icon) {
                true => b.icon,
                false => String::new(),
            },
            text: line(&b.text, MAX_BADGE),
        });
        // A picture alone is a riddle.
        let badge = badge.filter(|b| !b.text.is_empty());
        (!text.is_empty()).then_some(Note { text, tags, badge })
    }
}

/// One line without control characters.
fn line(s: &str, max: usize) -> String {
    let clean: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    clean.join(" ").chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module that ignores its input. `run` is WebAssembly text.
    fn plugin(fields: &str, data: &str, run: &str, more: &str) -> Vec<u8> {
        let manifest = format!(
            "[plugin]\nname='t'\ntitle='Test'\nversion='1.0.0'\nkind='enrichment'\napi=1\n[reads]\nfields={fields}\n[writes]\nnamespace='t'\n"
        );
        let text = format!(
            r#"(module {more}
              (memory (export "memory") 1)
              (data (i32.const 8) "{}")
              (func (export "alloc") (param i32) (result i32) (i32.const 4096))
              (func (export "run") (param i32 i32) (result i64) {run})
              (@custom "happenings" "{}"))"#,
            data.replace('"', "\\22"),
            manifest.replace('\n', "\\0a")
        );
        wat::parse_str(text).unwrap()
    }

    fn says(data: &str) -> Result<Said, HostError> {
        let run = format!("(i64.const {})", (8u64 << 32) | data.len() as u64);
        let p = Plugin::load(&plugin("['title']", data, &run, "")).unwrap();
        p.run(&p.input(&Event::default(), true))
    }

    #[test]
    fn a_note_is_cut_to_size_and_stays_in_its_namespace() {
        let n = says(
            r#"{"text":" Ein  Satz ","tags":[{"id":"t:1","label":"Eins"},{"id":"sdg:4","label":"fremd"}]}"#,
        );
        let Said::Note(n) = n.unwrap() else {
            panic!("no note");
        };
        assert_eq!((n.text.as_str(), n.tags.len()), ("Ein Satz", 1));
        assert_eq!(n.badge, None);
        let badge = |b: &str| match says(&format!(r#"{{"text":"A","badge":{b}}}"#)).unwrap() {
            Said::Note(n) => n.badge,
            _ => None,
        };
        let long = badge(r#"{"icon":"fremd","text":"Ein viel zu langes Schild"}"#).unwrap();
        assert_eq!((&*long.icon, &*long.text), ("", "Ein viel zu langes S"));
        assert_eq!(badge(r#"{"icon":"fremd","text":" "}"#), None);
        assert!(says("null").unwrap() == Said::Nothing);
        assert!(says(r#"{"text":""}"#).unwrap() == Said::Nothing);
        assert!(matches!(says("Hallo"), Err(HostError::Answer)));
        // It has no question in its manifest.
        assert!(matches!(says(r#"{"ask":true}"#), Err(HostError::Answer)));
    }

    #[test]
    fn it_sees_only_what_it_declared() {
        let p = Plugin::load(&plugin("['title']", "", "(i64.const 0)", "")).unwrap();
        let event = Event {
            title: "ä".repeat(9000),
            city: "geheim".into(),
            ..Event::default()
        };
        let input = p.input(&event, true);
        assert!(!input.contains("model"));
        assert!(!input.contains("geheim") && input.contains("title") && input.len() < 17_000);
        assert!(Plugin::load(&plugin("['answers']", "", "(i64.const 0)", "")).is_err());
    }

    #[test]
    fn nothing_gets_out_and_nothing_runs_forever() {
        let import = r#"(import "env" "fetch" (func))"#;
        let e = Plugin::load(&plugin("[]", "", "(i64.const 0)", import)).err();
        assert!(matches!(e, Some(HostError::Imports(n)) if n == "env.fetch"));

        let go = |run: &str| {
            let mut p = Plugin::load(&plugin("[]", "", run, "")).unwrap();
            p.fuel = 1_000_000;
            p.run("{}")
        };
        assert!(matches!(
            go("(loop br 0) (i64.const 0)"),
            Err(HostError::Crash)
        ));
        // `run` calls itself.
        assert!(matches!(
            go("(call 1 (local.get 0) (local.get 1))"),
            Err(HostError::Crash)
        ));
        // Too much memory is refused, which this one takes as a reason to stop.
        let greedy = "(if (i32.eq (memory.grow (i32.const 1000)) (i32.const -1)) (then unreachable)) (i64.const 0)";
        assert!(matches!(go(greedy), Err(HostError::Crash)));
        // Answers that point outside of its memory.
        for out in [u64::MAX, (70_000u64 << 32) | 10, 0xffff_ffff] {
            let e = go(&format!("(i64.const {})", out as i64));
            assert!(matches!(e, Err(HostError::Answer)));
        }
    }

    #[test]
    fn what_the_model_says_goes_along() {
        let input = r#"{"api":1,"event":{"title":"A"},"model":true}"#;
        let said = Plugin::answered(input, "Gern:\n```json\n{\"ziele\":[4]}\n```").unwrap();
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(said["answer"]["ziele"][0], 4);
        assert_eq!(said["event"]["title"], "A");
        for bad in ["", "Weiß nicht", "}{", "{kaputt}"] {
            assert!(Plugin::answered(input, bad).is_err());
        }
        assert!(Plugin::answered(input, &format!("{{\"a\":\"{}\"}}", "b".repeat(20_000))).is_err());
    }

    #[test]
    fn other_files_are_no_plugins() {
        assert!(matches!(Plugin::load(b"<html>"), Err(HostError::NoPlugin)));
        assert!(matches!(
            Plugin::load(b"\0asm\x01\0\0\0"),
            Err(HostError::NoPlugin)
        ));
        assert!(Plugin::load(b"\0asm").is_err());
        let good = plugin("[]", "", "(i64.const 0)", "");
        for n in 4..good.len() {
            let _ = Plugin::load(&good[..n]);
        }
    }
}
