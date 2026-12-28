//! Signatures on requests, as the Fediverse uses them: draft-cavage-http-signatures-12 with
//! RSA and SHA-256. Mastodon, Gancio, Mobilizon and GoToSocial all understand them. RFC 9421
//! can follow when somebody asks for it.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::{
    DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey, LineEnding,
};
use rsa::{Pkcs1v15Sign, RsaPrivateKey, RsaPublicKey};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// How far a clock may be off, and how long a request may wait in somebody's queue.
const PATIENCE: Duration = Duration::hours(12);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SignError {
    #[error("key cannot be read")]
    Key,
    #[error("request is not signed")]
    Missing,
    #[error("signature leaves out {0}")]
    Uncovered(&'static str),
    #[error("signature is too old or from the future")]
    Date,
    #[error("body is not the one that was signed")]
    Digest,
    #[error("signature does not fit")]
    Wrong,
}

/// The key of an index. All its calendars use the same one.
pub struct Key {
    pair: RsaKeyPair,
    public: String,
}

impl Key {
    /// A new private key as PEM, to keep. Takes a moment.
    pub fn generate() -> Result<String, SignError> {
        let key = RsaPrivateKey::new(&mut rand_core::OsRng, 2048).map_err(|_| SignError::Key)?;
        let pem = key.to_pkcs8_pem(LineEnding::LF);
        Ok(pem.map_err(|_| SignError::Key)?.to_string())
    }

    pub fn from_pem(pem: &str) -> Result<Key, SignError> {
        let key = RsaPrivateKey::from_pkcs8_pem(pem).map_err(|_| SignError::Key)?;
        let der = key.to_pkcs8_der().map_err(|_| SignError::Key)?;
        let public = key.to_public_key().to_public_key_pem(LineEnding::LF);
        Ok(Key {
            pair: RsaKeyPair::from_pkcs8(der.as_bytes()).map_err(|_| SignError::Key)?,
            public: public.map_err(|_| SignError::Key)?,
        })
    }

    pub fn public_pem(&self) -> &str {
        &self.public
    }

    /// Headers to send along. Without a body it is a GET.
    pub fn sign(
        &self,
        key_id: &str,
        host: &str,
        target: &str,
        body: Option<&[u8]>,
        now: DateTime<Utc>,
    ) -> Result<Vec<(&'static str, String)>, SignError> {
        let date = now.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
        let verb = if body.is_some() { "post" } else { "get" };
        let mut text = format!("(request-target): {verb} {target}\nhost: {host}\ndate: {date}");
        let mut covered = "(request-target) host date".to_owned();
        let mut headers = vec![("date", date)];
        if let Some(body) = body {
            let digest = digest(body);
            text += &format!("\ndigest: {digest}");
            covered += " digest";
            headers.push(("digest", digest));
        }
        let mut sig = vec![0; self.pair.public().modulus_len()];
        self.pair
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                text.as_bytes(),
                &mut sig,
            )
            .map_err(|_| SignError::Key)?;
        headers.push((
            "signature",
            format!(
                r#"keyId="{key_id}",algorithm="rsa-sha256",headers="{covered}",signature="{}""#,
                STANDARD.encode(sig)
            ),
        ));
        Ok(headers)
    }
}

pub fn digest(body: &[u8]) -> String {
    format!("SHA-256={}", STANDARD.encode(Sha256::digest(body)))
}

/// A POST as it came in.
pub struct Request<'a> {
    /// Path and query.
    pub target: &'a str,
    /// Names in lower case.
    pub headers: &'a HashMap<String, String>,
    pub body: &'a [u8],
}

impl Request<'_> {
    fn signature(&self) -> HashMap<&str, &str> {
        self.headers
            .get("signature")
            .map(String::as_str)
            .unwrap_or_default()
            .split(',')
            .filter_map(|part| part.trim().split_once('='))
            .map(|(k, v)| (k, v.trim_matches('"')))
            .collect()
    }

    /// Address of the key they say they signed with.
    pub fn key_id(&self) -> Option<String> {
        self.signature().get("keyId").map(|k| (*k).to_owned())
    }

    /// Everything that can be checked without the key: cheap, so it comes first.
    pub fn plausible(&self, now: DateTime<Utc>) -> Result<(), SignError> {
        let sig = self.signature();
        let covered: Vec<&str> = sig
            .get("headers")
            .ok_or(SignError::Missing)?
            .split(' ')
            .collect();
        for must in ["(request-target)", "host", "date", "digest"] {
            if !covered.contains(&must) {
                return Err(SignError::Uncovered(must));
            }
        }
        let date = self.headers.get("date").ok_or(SignError::Date)?;
        let date = DateTime::parse_from_rfc2822(date).map_err(|_| SignError::Date)?;
        if (now - date.to_utc()).abs() > PATIENCE {
            return Err(SignError::Date);
        }
        // Several digests may stand side by side. Only the strong one counts.
        let theirs = self.headers.get("digest").ok_or(SignError::Digest)?;
        let ours = digest(self.body);
        let (_, ours) = ours.split_once('=').ok_or(SignError::Digest)?;
        let same = theirs.split(',').any(|d| {
            d.trim()
                .split_once('=')
                .is_some_and(|(k, v)| k.eq_ignore_ascii_case("sha-256") && v == ours)
        });
        same.then_some(()).ok_or(SignError::Digest)
    }

    pub fn verify(&self, public_pem: &str, now: DateTime<Utc>) -> Result<(), SignError> {
        self.plausible(now)?;
        // Refuses keys of more than 4096 bits, which would only cost us time.
        let key = RsaPublicKey::from_public_key_pem(public_pem)
            .or_else(|_| RsaPublicKey::from_pkcs1_pem(public_pem))
            .map_err(|_| SignError::Key)?;
        let sig = self.signature();
        let mut lines = Vec::new();
        for name in sig.get("headers").ok_or(SignError::Missing)?.split(' ') {
            lines.push(match name {
                "(request-target)" => format!("{name}: post {}", self.target),
                _ => format!(
                    "{name}: {}",
                    self.headers.get(name).ok_or(SignError::Wrong)?
                ),
            });
        }
        let bytes = STANDARD
            .decode(sig.get("signature").ok_or(SignError::Missing)?)
            .map_err(|_| SignError::Wrong)?;
        let hash = Sha256::digest(lines.join("\n"));
        key.verify(Pkcs1v15Sign::new::<Sha256>(), &hash, &bytes)
            .map_err(|_| SignError::Wrong)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_opens_with_its_key_and_unchanged_only() {
        let key = Key::from_pem(&Key::generate().unwrap()).unwrap();
        let now = Utc::now();
        let body = br#"{"type":"Follow"}"#;
        let signed = key.sign(
            "https://a.example/u#main-key",
            "b.example",
            "/ap-inbox",
            Some(body),
            now,
        );
        let mut headers: HashMap<String, String> = signed
            .unwrap()
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        headers.insert("host".into(), "b.example".into());
        let ask = |target, headers: &HashMap<_, _>, body: &[u8], now| {
            let r = Request {
                target,
                headers,
                body,
            };
            assert_eq!(r.key_id().as_deref(), Some("https://a.example/u#main-key"));
            r.verify(key.public_pem(), now)
        };
        assert_eq!(ask("/ap-inbox", &headers, body, now), Ok(()));
        assert_eq!(ask("/other", &headers, body, now), Err(SignError::Wrong));
        assert_eq!(
            ask("/ap-inbox", &headers, b"{}", now),
            Err(SignError::Digest)
        );
        let late = now + Duration::hours(13);
        assert_eq!(ask("/ap-inbox", &headers, body, late), Err(SignError::Date));
        let other = Key::from_pem(&Key::generate().unwrap()).unwrap();
        let r = Request {
            target: "/ap-inbox",
            headers: &headers,
            body,
        };
        assert_eq!(r.verify(other.public_pem(), now), Err(SignError::Wrong));

        // A signature that does not speak of the body proves nothing about it.
        let bare = headers["signature"].replace(" digest", "");
        headers.insert("signature".into(), bare);
        let r = Request {
            target: "/ap-inbox",
            headers: &headers,
            body,
        };
        assert_eq!(
            r.verify(key.public_pem(), now),
            Err(SignError::Uncovered("digest"))
        );
        assert_eq!(
            Request {
                target: "/",
                headers: &HashMap::new(),
                body
            }
            .verify("", now),
            Err(SignError::Missing)
        );
    }
}
