//! Several people on one instance: who may join, who answers for it, and how often
//! strangers may knock (ADR 0021).

use crate::App;
use happenings_store::Profile;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Signup {
    /// Personal links only. An instance at home stays like this.
    #[default]
    Closed,
    Invite,
    Open,
}

impl std::str::FromStr for Signup {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "closed" => Ok(Signup::Closed),
            "invite" => Ok(Signup::Invite),
            "open" => Ok(Signup::Open),
            _ => Err("expected closed, invite or open"),
        }
    }
}

/// What admins write about their instance.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Community {
    pub signup: Signup,
    /// Name and postal address of whoever answers for the instance.
    pub operator: String,
    pub contact: String,
    pub rules: String,
}

const KEY: &str = "community";

impl Community {
    pub async fn load(app: &App) -> anyhow::Result<Community> {
        Ok(match app.store.instance(KEY).await? {
            Some(json) => serde_json::from_str(&json)?,
            None => Community {
                signup: app.config.signup,
                ..Community::default()
            },
        })
    }

    pub async fn save(&self, app: &App) -> anyhow::Result<()> {
        app.store
            .set_instance(KEY, &serde_json::to_string(self)?)
            .await?;
        Ok(())
    }

    /// What is missing for the door they want.
    pub fn missing(&self, app: &App) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.signup != Signup::Closed && app.config.admin_token.is_none() {
            out.push(
                "Ohne HAPPENINGS_ADMIN_TOKEN wären alle Admin. Setze ihn, bevor andere dazukommen.",
            );
        }
        if self.signup == Signup::Open {
            if app.mailer.is_none() {
                out.push("Wenn alle beitreten dürfen, müssen Adressen bestätigt werden. Dafür braucht die Instanz ein Postfach (HAPPENINGS_SMTP_URL).");
            }
            if self.operator.trim().is_empty() || self.contact.trim().is_empty() {
                out.push("Wer beitritt, muss wissen, wer die Instanz betreibt. Trag Namen, Anschrift und Kontakt unter Instanz ein.");
            }
        }
        out
    }

    /// The door as it really is: never further open than its requirements allow.
    pub fn door(&self, app: &App) -> Signup {
        match self.signup {
            s if self.missing(app).is_empty() => s,
            Signup::Open if app.config.admin_token.is_some() => Signup::Invite,
            _ => Signup::Closed,
        }
    }
}

/// Where calendar invitations for this person may go. Among strangers only to an address
/// they confirmed, or an instance could be used to pester others.
pub fn invite_to(door: Signup, p: &Profile) -> Option<&str> {
    let to = p.settings.invite_to.as_str();
    let trusted = door == Signup::Closed || p.role == happenings_store::Role::Admin;
    let own = p
        .email
        .as_deref()
        .is_some_and(|e| e.eq_ignore_ascii_case(to));
    (!to.is_empty() && (trusted || own)).then_some(to)
}

/// An e-mail address in the form we keep it, if it looks like one.
pub fn mail_address(s: &str) -> Option<String> {
    let s = s.trim().to_lowercase();
    let (user, host) = s.split_once('@')?;
    let fine = !user.is_empty()
        && host.contains('.')
        && !host.contains('@')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && s.len() < 200
        && !s.contains(|c: char| c.is_whitespace() || c.is_control() || "<>,;\"()".contains(c));
    fine.then_some(s)
}

/// Counts in memory how often something happened lately. A restart forgets it, and that is fine.
#[derive(Default)]
pub struct Limits(Mutex<HashMap<String, Vec<Instant>>>);

impl Limits {
    pub fn allow(&self, what: &str, times: usize, within: Duration) -> bool {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if all.len() > 10_000 {
            all.retain(|_, v| {
                v.last()
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(3600))
            });
        }
        let seen = all.entry(what.to_owned()).or_default();
        seen.retain(|t| t.elapsed() < within);
        let ok = seen.len() < times;
        if ok {
            seen.push(Instant::now());
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(
            mail_address(" Jana@Hof.Example "),
            Some("jana@hof.example".into())
        );
        for bad in [
            "",
            "jana",
            "@hof.example",
            "a@b",
            "a@b.c@d.e",
            "x <a@b.c>",
            "a@b.c,d@e.f",
            "a@b.c\r\nBcc: d",
        ] {
            assert_eq!(mail_address(bad), None, "{bad}");
        }
    }

    #[test]
    fn limits_count_each_thing_alone() {
        let l = Limits::default();
        let hour = Duration::from_secs(3600);
        assert!(l.allow("a", 2, hour) && l.allow("a", 2, hour) && !l.allow("a", 2, hour));
        assert!(l.allow("b", 2, hour));
    }
}
