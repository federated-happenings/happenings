//! Hermes as an agent that does jobs for us, through the runs of its API server (ADR 0071).
//!
//! It is one that runs already, under an address somebody entered. We hand it a text, get a
//! number, and ask with it how far things are. Nothing here knows what the job is about.

use serde_json::{json, Value};
use std::sync::LazyLock;
use std::time::Duration;

const CONNECT: Duration = Duration::from_secs(10);
const ANSWER: Duration = Duration::from_secs(30);
/// The longest answer we take.
const MAX_BYTES: usize = 4 * 1024 * 1024;

/// No redirects: the key goes to the address it was entered for and nowhere else. The address may
/// be in the local network, because only admins set it.
static HTTP: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(CONNECT)
        .timeout(ANSWER)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()
});

/// Toolsets with which a website that tricks the agent could do harm.
const RISKY: [&str; 14] = [
    "terminal",
    "file",
    "code_execution",
    "coding",
    "debugging",
    "computer_use",
    "cronjob",
    "delegation",
    "connections",
    "messaging",
    "discord",
    "discord_admin",
    "project",
    "skills",
];

/// Why it cannot be asked right now. This is about the agent, not about the job.
#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error("Hermes ist nicht erreichbar")]
    Away,
    #[error("Hermes nimmt den Schlüssel nicht an")]
    Key,
    #[error("Unter der Adresse gibt es keine Schnittstelle für Aufträge")]
    Unknown,
    #[error("Hermes ist beschäftigt")]
    Busy,
    #[error("Hermes antwortet mit einem Fehler (Status {0})")]
    Status(u16),
    #[error("Hermes antwortet anders als erwartet")]
    Strange,
}

type Result<T> = std::result::Result<T, Trouble>;

/// How far a job is.
#[derive(Debug, PartialEq)]
pub enum State {
    Running,
    Done {
        text: String,
        model: String,
    },
    /// The agent itself had a problem, such as no language model.
    Broken,
    /// It wants to do something a person would have to allow.
    Asks,
    /// It does not know this job any more.
    Gone,
}

/// What a test of the connection shows.
#[derive(Debug, Default, PartialEq)]
pub struct Abilities {
    pub browser: bool,
    /// Tools it could be tricked into using.
    pub risky: Vec<String>,
    /// It did not say which tools it has.
    pub silent: bool,
}

pub struct Hermes<'a> {
    pub url: &'a str,
    pub key: &'a str,
}

impl Hermes<'_> {
    async fn ask(&self, path: &str, body: Option<(&Value, &str)>) -> Result<Value> {
        let http = HTTP.as_ref().ok_or(Trouble::Away)?;
        let url = format!("{}{path}", self.url);
        let request = match body {
            Some((json, once)) => http.post(url).json(json).header("Idempotency-Key", once),
            None => http.get(url),
        };
        let sent = request
            .bearer_auth(self.key)
            // What it remembers of our jobs stays apart from what it knows of people.
            .header("X-Hermes-Session-Key", "happenings")
            .send()
            .await;
        let mut response = sent.map_err(|_| Trouble::Away)?;
        match response.status().as_u16() {
            200..=299 => {}
            401 | 403 => return Err(Trouble::Key),
            404 | 405 => return Err(Trouble::Unknown),
            429 => return Err(Trouble::Busy),
            status => return Err(Trouble::Status(status)),
        }
        let mut bytes = Vec::new();
        while let Some(more) = response.chunk().await.map_err(|_| Trouble::Away)? {
            bytes.extend_from_slice(&more);
            if bytes.len() > MAX_BYTES {
                return Err(Trouble::Strange);
            }
        }
        serde_json::from_slice(&bytes).map_err(|_| Trouble::Strange)
    }

    /// Hands in a job and returns its number. The same `once` twice is one job.
    pub async fn start(
        &self,
        rules: &str,
        task: &str,
        session: &str,
        once: &str,
    ) -> Result<String> {
        let body = json!({"instructions": rules, "input": task, "session_id": session});
        let answer = self.ask("/v1/runs", Some((&body, once))).await?;
        let run = answer["run_id"].as_str().unwrap_or_default();
        // It becomes part of an address.
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        match !run.is_empty() && run.len() < 200 && run.chars().all(plain) {
            true => Ok(run.to_owned()),
            false => Err(Trouble::Strange),
        }
    }

    pub async fn state(&self, run: &str) -> Result<State> {
        let answer = match self.ask(&format!("/v1/runs/{run}"), None).await {
            Err(Trouble::Unknown) => return Ok(State::Gone),
            other => other?,
        };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        Ok(match answer["status"].as_str() {
            Some("completed") => State::Done {
                text: text(&answer["output"]),
                // Its own name says little. What really answered stands in `runtime`.
                model: match text(&answer["runtime"]["model"]) {
                    m if m.is_empty() => text(&answer["model"]),
                    m => m,
                },
            },
            Some("failed" | "cancelled" | "interrupted") => {
                tracing::warn!("hermes: {run} {}: {}", answer["status"], answer["error"]);
                State::Broken
            }
            Some("waiting_for_approval") => State::Asks,
            Some(_) => State::Running,
            None => return Err(Trouble::Strange),
        })
    }

    /// Whether that worked makes no difference to us.
    pub async fn stop(&self, run: &str) {
        let body = json!({});
        for how in ["stop", "cancel"] {
            let once = format!("{how}-{run}");
            let path = format!("/v1/runs/{run}/{how}");
            if self.ask(&path, Some((&body, &once))).await.is_ok() {
                return;
            }
        }
    }

    pub async fn check(&self) -> Result<Abilities> {
        let can = self.ask("/v1/capabilities", None).await?;
        if can["features"]["run_submission"] != true {
            return Err(Trouble::Unknown);
        }
        let Ok(tools) = self.ask("/v1/toolsets", None).await else {
            return Ok(Abilities {
                silent: true,
                ..Abilities::default()
            });
        };
        let list = [&tools, &tools["data"], &tools["toolsets"]];
        let list = list.into_iter().find_map(Value::as_array);
        let on: Vec<&str> = list
            .into_iter()
            .flatten()
            .filter(|t| t["enabled"] == true)
            .filter_map(|t| t["name"].as_str())
            .collect();
        Ok(Abilities {
            browser: on.contains(&"browser"),
            risky: RISKY
                .iter()
                .filter(|r| on.contains(r))
                .map(|r| r.to_string())
                .collect(),
            silent: list.is_none(),
        })
    }
}
