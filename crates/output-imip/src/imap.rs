//! The few IMAP commands we need.

use crate::{decode, parse_reply, MailError, Reply};
use futures::TryStreamExt;
use std::sync::Arc;
use tokio::net::TcpStream;
use tokio_rustls::rustls::{pki_types::ServerName, ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;
use url::Url;

/// More than enough for a mailbox of its own, and a limit for a shared one.
const MAX_PER_RUN: usize = 50;

fn err(e: impl std::fmt::Display) -> MailError {
    MailError::Imap(e.to_string())
}

pub async fn unread(url: &Url) -> Result<Vec<Reply>, MailError> {
    if url.scheme() != "imaps" {
        return Err(MailError::Config(
            "HAPPENINGS_IMAP_URL must start with imaps://".into(),
        ));
    }
    let host = url.host_str().ok_or_else(|| err("no host"))?.to_owned();
    let tcp = TcpStream::connect((host.as_str(), url.port().unwrap_or(993)))
        .await
        .map_err(err)?;
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // Named explicitly: other crates may pull in a second provider, and then rustls cannot choose.
    #[allow(deprecated)]
    let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
    let tls = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(err)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(host).map_err(err)?;
    let stream = TlsConnector::from(Arc::new(tls))
        .connect(name, tcp)
        .await
        .map_err(err)?;

    let client = async_imap::Client::new(stream);
    let password = decode(url.password().unwrap_or_default());
    let mut session = client
        .login(decode(url.username()), password)
        .await
        .map_err(|e| err(e.0))?;
    session.select("INBOX").await.map_err(err)?;
    let mut ids: Vec<u32> = session
        .uid_search("UNSEEN")
        .await
        .map_err(err)?
        .into_iter()
        .collect();
    ids.sort_unstable();
    let mut replies = Vec::new();
    for id in ids.into_iter().rev().take(MAX_PER_RUN) {
        // PEEK leaves the mail unread, in case it is not for us.
        let mails: Vec<_> = session
            .uid_fetch(id.to_string(), "BODY.PEEK[]")
            .await
            .map_err(err)?
            .try_collect()
            .await
            .map_err(err)?;
        if let Some(reply) = mails.iter().find_map(|m| parse_reply(m.body()?)) {
            let _: Vec<_> = session
                .uid_store(id.to_string(), "+FLAGS (\\Seen)")
                .await
                .map_err(err)?
                .try_collect()
                .await
                .map_err(err)?;
            replies.push(reply);
        }
    }
    let _ = session.logout().await;
    Ok(replies)
}
