//! Every folder in `recipes/` has to give exactly the events it promises.
//!
//! `UPDATE_RECIPES=1 cargo test -p happenings-extract-recipe` writes `expected.json` anew. Read
//! the difference before you commit it: the test only knows that nothing changed.

use chrono::{DateTime, Utc};
use happenings_core::EventCandidate;
use happenings_extract_recipe::{built_in, Recipe};
use happenings_plugin_api::Context;
use serde_json::Value;
use std::path::{Path, PathBuf};

const TZ: chrono_tz::Tz = chrono_tz::Europe::Berlin;

fn folders() -> Vec<PathBuf> {
    let all = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut all: Vec<_> = std::fs::read_dir(all)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    all.sort();
    all
}

/// Only what the page says, with the hours as they are printed there.
fn short(c: &EventCandidate) -> Value {
    let mut v = serde_json::to_value(c).unwrap();
    let map = v.as_object_mut().unwrap();
    for key in ["provenance", "visibility", "source_uid"] {
        map.remove(key);
    }
    map.retain(|_, v| {
        !(v.is_null() || *v == Value::Bool(false) || v.as_array().is_some_and(Vec::is_empty))
    });
    for key in ["start_date", "end_date", "door_time"] {
        if let Some(t) = map.get_mut(key) {
            let utc: DateTime<Utc> = t.as_str().unwrap().parse().unwrap();
            *t = utc.with_timezone(&TZ).to_rfc3339().into();
        }
    }
    v
}

#[test]
fn recipes_give_what_they_promise() {
    let update = std::env::var_os("UPDATE_RECIPES").is_some();
    let folders = folders();
    assert!(!folders.is_empty());
    for folder in &folders {
        let name = folder.file_name().unwrap().to_str().unwrap();
        let read = |file: &str| std::fs::read_to_string(folder.join(file));
        let recipe =
            Recipe::parse(&read("recipe.toml").unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(recipe.id(), name, "the id is the name of the folder");
        // A feed is saved as it is.
        let page = read("test-page.html").or_else(|_| read("test-page.ics"));
        let cx = Context {
            source: recipe.source().as_str(),
            tz: TZ,
        };
        let found = recipe
            .extract_on(cx, &page.unwrap(), recipe.saved())
            .unwrap();
        assert!(!found.is_empty(), "{name} finds nothing");
        let mut found: Vec<Value> = found.iter().map(short).collect();
        for (i, more) in recipe.more_pages().iter().enumerate() {
            let page = read(&format!("test-page-{}.html", i + 2)).unwrap();
            let cx = Context {
                source: more.as_str(),
                tz: TZ,
            };
            let there = recipe.extract_on(cx, &page, recipe.saved()).unwrap();
            assert!(!there.is_empty(), "{name} finds nothing on {more}");
            found.extend(there.iter().map(short));
        }
        let found = Value::Array(found);
        let printed = format!("{}\n", serde_json::to_string_pretty(&found).unwrap());
        if update {
            std::fs::write(folder.join("expected.json"), printed).unwrap();
            continue;
        }
        let expected: Value = serde_json::from_str(&read("expected.json").unwrap()).unwrap();
        assert!(expected == found, "{name} now finds:\n{printed}");
    }
}

#[test]
fn line_ups_are_read_as_promised() {
    let update = std::env::var_os("UPDATE_RECIPES").is_some();
    for folder in folders() {
        let read = |file: &str| std::fs::read_to_string(folder.join(file));
        let recipe = Recipe::parse(&read("recipe.toml").unwrap()).unwrap();
        let Some(pages) = recipe.event_pages() else {
            assert!(read("test-event.html").is_err(), "a page nobody reads");
            continue;
        };
        let html = read("test-event.html").unwrap();
        assert!(recipe.lineup(recipe.source(), &html, TZ).is_empty());
        let found = recipe.lineup(&pages, &html, TZ);
        assert!(!found.is_empty(), "{} finds nobody", recipe.id());
        let found = serde_json::to_value(&found).unwrap();
        let printed = format!("{}\n", serde_json::to_string_pretty(&found).unwrap());
        if update {
            std::fs::write(folder.join("expected-lineup.json"), printed).unwrap();
            continue;
        }
        let expected = read("expected-lineup.json").unwrap();
        let expected: Value = serde_json::from_str(&expected).unwrap();
        assert!(expected == found, "{} now finds:\n{printed}", recipe.id());
    }
}

#[test]
fn the_program_brings_them_all_and_none_twice() {
    let all = built_in();
    assert_eq!(all.len(), folders().len());
    for r in &all {
        let claims = all.iter().filter(|o| o.page_for(r.source()).is_some());
        assert_eq!(claims.count(), 1, "{} is not alone", r.id());
    }
}
