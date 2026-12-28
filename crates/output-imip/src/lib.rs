//! Sends calendar invitations (`METHOD:REQUEST`) and reads replies via IMAP (ADR 0008).
//!
//! Works with Gmail, Outlook and any CalDAV calendar without provider-specific APIs.

mod imap;

use chrono::Utc;
use happenings_core::Answer;
use happenings_output_ical::{calendar, Item};
use lettre::message::header::ContentType;
use lettre::message::{Mailbox, MultiPart, SinglePart};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use mail_parser::{MessageParser, MimeHeaders};
use url::Url;

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error("mail settings: {0}")]
    Config(String),
    #[error("mail address: {0}")]
    Address(#[from] lettre::address::AddressError),
    #[error("mail content: {0}")]
    Content(#[from] lettre::error::Error),
    #[error("sending mail: {0}")]
    Smtp(#[from] lettre::transport::smtp::Error),
    #[error("reading mail: {0}")]
    Imap(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Request,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct Mailer {
    smtp: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
    imap: Option<Url>,
}

/// An answer that came back from someone's calendar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub uid: String,
    pub from: String,
    pub answer: Answer,
}

impl Mailer {
    /// `from` defaults to the user name in the SMTP address.
    pub fn new(smtp: &str, imap: Option<&str>, from: Option<&str>) -> Result<Self, MailError> {
        let config = |e: String| MailError::Config(e);
        let url = Url::parse(smtp).map_err(|e| config(format!("HAPPENINGS_SMTP_URL: {e}")))?;
        let user = decode(url.username());
        let imap = imap
            .map(|i| Url::parse(i).map_err(|e| config(format!("HAPPENINGS_IMAP_URL: {e}"))))
            .transpose()?;
        Ok(Mailer {
            smtp: AsyncSmtpTransport::<Tokio1Executor>::from_url(smtp)?.build(),
            from: from.unwrap_or(&user).parse()?,
            imap,
        })
    }

    pub async fn send(&self, to: &str, method: Method, item: Item) -> Result<(), MailError> {
        self.smtp.send(self.message(to, method, item)?).await?;
        Ok(())
    }

    /// A plain letter, for links to sign in with.
    pub async fn write(&self, to: &str, subject: &str, text: String) -> Result<(), MailError> {
        let letter = Message::builder()
            .from(self.from.clone())
            .to(to.parse()?)
            .subject(subject.replace(['\r', '\n', '\u{ad}'], ""))
            .singlepart(SinglePart::plain(text))?;
        self.smtp.send(letter).await?;
        Ok(())
    }

    fn message(&self, to: &str, method: Method, mut item: Item) -> Result<Message, MailError> {
        let to: Mailbox = to.parse()?;
        let name = match method {
            Method::Request => "REQUEST",
            Method::Cancel => "CANCEL",
        };
        item.cancelled |= method == Method::Cancel;
        item.extra = vec![
            format!("ORGANIZER;CN=happenings:mailto:{}", self.from.email),
            format!(
                "ATTENDEE;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:{}",
                to.email
            ),
        ];
        let subject = match method {
            Method::Request => item.title.clone(),
            Method::Cancel => format!("Abgesagt: {}", item.title),
        };
        let text = [
            &item.title,
            &item.location,
            &item.description,
            item.url.as_ref().unwrap_or(&String::new()),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n\n");
        let ics = calendar("", Some(name), &[item], Utc::now());
        let kind = ContentType::parse(&format!("text/calendar; charset=utf-8; method={name}"))
            .map_err(|e| MailError::Config(e.to_string()))?;
        Ok(Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(subject.replace(['\r', '\n', '\u{ad}'], ""))
            .multipart(
                MultiPart::alternative()
                    .singlepart(SinglePart::plain(text))
                    .singlepart(SinglePart::builder().header(kind).body(ics)),
            )?)
    }

    /// Reads unread replies and marks only those as read. Everything else in the mailbox stays untouched.
    pub async fn replies(&self) -> Result<Vec<Reply>, MailError> {
        match &self.imap {
            Some(url) => imap::unread(url).await,
            None => Ok(Vec::new()),
        }
    }
}

pub(crate) fn decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

/// Finds a `METHOD:REPLY` calendar part in a raw mail.
pub fn parse_reply(raw: &[u8]) -> Option<Reply> {
    let mail = MessageParser::default().parse(raw)?;
    let from = mail.from()?.first()?.address()?.to_ascii_lowercase();
    let part = mail.parts.iter().find(|p| {
        p.content_type()
            .is_some_and(|c| c.ctype() == "text" && c.subtype() == Some("calendar"))
    })?;
    let ics = std::str::from_utf8(part.contents()).ok()?;
    let ics = ics
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
    if !ics.lines().any(|l| l.trim_end() == "METHOD:REPLY") {
        return None;
    }
    let uid = ics
        .lines()
        .find_map(|l| l.strip_prefix("UID:"))?
        .trim()
        .to_owned();
    let attendee = ics
        .lines()
        .find(|l| l.starts_with("ATTENDEE"))?
        .to_ascii_uppercase();
    let answer = if attendee.contains("PARTSTAT=ACCEPTED") {
        Answer::Yes
    } else if attendee.contains("PARTSTAT=TENTATIVE") {
        Answer::Maybe
    } else if attendee.contains("PARTSTAT=DECLINED") {
        Answer::No
    } else {
        return None;
    };
    Some(Reply { uid, from, answer })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn mailer() -> Mailer {
        Mailer::new(
            "smtps://happenings%40mail.example:pw@mail.example:465",
            None,
            None,
        )
        .unwrap()
    }

    fn item() -> Item {
        let start = Utc.with_ymd_and_hms(2027, 1, 15, 19, 0, 0).unwrap();
        Item {
            uid: "event-7-1@happenings".into(),
            sequence: 0,
            title: "Moiré Moiré".into(),
            start,
            end: start + Duration::hours(3),
            days: None,
            location: "Kellerclub".into(),
            description: String::new(),
            url: None,
            cancelled: false,
            tentative: false,
            extra: Vec::new(),
        }
    }

    #[test]
    fn builds_an_invitation_calendars_accept() {
        let raw = mailer()
            .message("ich@kalender.example", Method::Request, item())
            .unwrap()
            .formatted();
        let mail = MessageParser::default().parse(&raw).unwrap();
        let part = mail
            .parts
            .iter()
            .find(|p| {
                p.content_type()
                    .is_some_and(|c| c.subtype() == Some("calendar"))
            })
            .unwrap();
        assert_eq!(
            part.content_type().unwrap().attribute("method"),
            Some("REQUEST")
        );
        let ics = std::str::from_utf8(part.contents())
            .unwrap()
            .replace("\r\n ", "");
        assert!(ics.contains("METHOD:REQUEST"));
        assert!(ics.contains("mailto:ich@kalender.example"));
        assert!(ics.contains("ORGANIZER;CN=happenings:mailto:happenings@mail.example"));
    }

    #[test]
    fn reads_a_reply_from_google() {
        let raw = include_bytes!("../tests/fixtures/google-reply.eml");
        let reply = parse_reply(raw).unwrap();
        assert_eq!(
            reply,
            Reply {
                uid: "event-7-1@happenings".into(),
                from: "ich@gmail.example".into(),
                answer: Answer::Yes
            }
        );
    }

    #[test]
    fn ignores_other_mail() {
        assert_eq!(
            parse_reply(b"From: a@b.example\r\nSubject: Hallo\r\n\r\nHi"),
            None
        );
        let own = mailer()
            .message("ich@kalender.example", Method::Request, item())
            .unwrap()
            .formatted();
        assert_eq!(parse_reply(&own), None);
    }
}
