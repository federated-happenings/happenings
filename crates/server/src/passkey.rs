//! Checks what a browser says about a passkey (WebAuthn), without attestation.
//!
//! Small on purpose: we ask for keys with user verification and do not care which device
//! made them. The browser hands us the public key ready to use, so there is no CBOR here.
//! Lying about one's own public key only locks oneself out.

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD as B64};
use ring::hmac;
use ring::signature::{self, UnparsedPublicKey, VerificationAlgorithm};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(300);
const RANDOM: usize = 16;
/// Random bytes and the time.
const HEAD: usize = RANDOM + 8;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum PasskeyError {
    #[error("Das hat zu lange gedauert. Versuch es noch einmal.")]
    Late,
    #[error("Dieser Passkey passt nicht zu dieser Seite.")]
    Elsewhere,
    #[error("Das Gerät hat nicht geprüft, wer es benutzt. Richte eine Bildschirmsperre ein.")]
    Unverified,
    #[error("Dieser Passkey ist nicht lesbar.")]
    Unreadable,
    #[error("Dieser Passkey stimmt nicht.")]
    Wrong,
}

/// Where passkeys belong: the host name and the full origin of this instance.
#[derive(Debug, Clone)]
pub struct Place {
    pub host: String,
    pub origin: String,
}

impl Place {
    /// `None` where browsers offer no passkeys: plain http, or an address without a name.
    pub fn of(public_url: &str) -> Option<Place> {
        let url = url::Url::parse(public_url).ok()?;
        let url::Host::Domain(host) = url.host()? else {
            return None;
        };
        (url.scheme() == "https" || host == "localhost").then(|| Place {
            host: host.to_owned(),
            origin: url.origin().ascii_serialization(),
        })
    }
}

/// Questions we asked. Each may be answered once, soon, and only for what it was asked for.
/// They carry our signature instead of being kept, so asking for many takes no room from others.
pub struct Questions {
    key: hmac::Key,
    start: Instant,
    answered: Mutex<HashMap<String, Instant>>,
}

impl Questions {
    pub fn new() -> anyhow::Result<Questions> {
        Ok(Questions {
            key: hmac::Key::new(hmac::HMAC_SHA256, &crate::auth::random::<32>()?),
            start: Instant::now(),
            answered: Mutex::default(),
        })
    }

    pub fn ask(&self, purpose: &str) -> anyhow::Result<String> {
        let mut question = crate::auth::random::<RANDOM>()?.to_vec();
        let now = u64::try_from(self.start.elapsed().as_millis())?;
        question.extend_from_slice(&now.to_be_bytes());
        let signed = [&question, purpose.as_bytes()].concat();
        question.extend_from_slice(hmac::sign(&self.key, &signed).as_ref());
        Ok(B64.encode(question))
    }

    /// Did we ask this, for this, and not too long ago?
    fn asked(&self, question: &str, purpose: &str) -> bool {
        let Ok(question) = B64.decode(question) else {
            return false;
        };
        let Some((head, tag)) = question.split_at_checked(HEAD) else {
            return false;
        };
        let signed = [head, purpose.as_bytes()].concat();
        if hmac::verify(&self.key, &signed, tag).is_err() {
            return false;
        }
        let when = head[RANDOM..].try_into().map_or(0, u64::from_be_bytes);
        let age = self
            .start
            .elapsed()
            .checked_sub(Duration::from_millis(when));
        age.is_some_and(|a| a < PATIENCE)
    }

    /// Takes a good answer. `false`: this question had one already.
    fn answer(&self, question: String) -> bool {
        let mut answered = self.answered.lock().unwrap_or_else(|e| e.into_inner());
        answered.retain(|_, when| when.elapsed() < PATIENCE);
        answered.insert(question, Instant::now()).is_none()
    }
}

/// What the browser sends, everything base64url.
#[derive(Debug, Clone, Deserialize)]
pub struct Said {
    pub id: String,
    pub client: String,
    pub data: String,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub key: String,
}

#[derive(Deserialize)]
struct Client {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(default, rename = "crossOrigin")]
    cross_origin: bool,
}

/// A new passkey that was checked: public key and counter.
pub struct Fresh {
    pub key: Vec<u8>,
    pub counter: u32,
}

/// Checks a newly made passkey.
pub fn made(s: &Said, at: &Place, q: &Questions, purpose: &str) -> Result<Fresh, PasskeyError> {
    let (_, counter, question) = check(s, at, q, purpose, "webauthn.create")?;
    let key = decode(&s.key)?;
    algorithm(&key)?;
    if s.id.is_empty() || s.id.len() > 1400 || decode(&s.id).is_err() {
        return Err(PasskeyError::Unreadable);
    }
    if !q.answer(question) {
        return Err(PasskeyError::Late);
    }
    Ok(Fresh { key, counter })
}

/// Checks a signature with a known passkey. Returns the new counter.
pub fn used(
    s: &Said,
    at: &Place,
    q: &Questions,
    purpose: &str,
    key: &[u8],
    counter: u32,
) -> Result<u32, PasskeyError> {
    let (signed, now, question) = check(s, at, q, purpose, "webauthn.get")?;
    let (algorithm, raw) = algorithm(key)?;
    UnparsedPublicKey::new(algorithm, raw)
        .verify(&signed, &decode(&s.signature)?)
        .map_err(|_| PasskeyError::Wrong)?;
    // Synced passkeys always say 0. Any other that does not count up was copied.
    if (now != 0 || counter != 0) && now <= counter {
        return Err(PasskeyError::Wrong);
    }
    if !q.answer(question) {
        return Err(PasskeyError::Late);
    }
    Ok(now)
}

/// Everything both have in common. Returns what is signed, the counter, and the question.
fn check(
    s: &Said,
    at: &Place,
    q: &Questions,
    purpose: &str,
    kind: &str,
) -> Result<(Vec<u8>, u32, String), PasskeyError> {
    let client = decode(&s.client)?;
    let c: Client = serde_json::from_slice(&client).map_err(|_| PasskeyError::Unreadable)?;
    if !q.asked(&c.challenge, purpose) {
        return Err(PasskeyError::Late);
    }
    if c.kind != kind || c.origin != at.origin || c.cross_origin {
        return Err(PasskeyError::Elsewhere);
    }
    // 32 bytes digest of the host, one byte of flags, four bytes of counter.
    let mut data = decode(&s.data)?;
    if data.len() < 37 {
        return Err(PasskeyError::Unreadable);
    }
    if data[..32] != Sha256::digest(&at.host)[..] {
        return Err(PasskeyError::Elsewhere);
    }
    const PRESENT: u8 = 1;
    const VERIFIED: u8 = 4;
    if data[32] & (PRESENT | VERIFIED) != PRESENT | VERIFIED {
        return Err(PasskeyError::Unverified);
    }
    let counter = u32::from_be_bytes([data[33], data[34], data[35], data[36]]);
    data.extend_from_slice(&Sha256::digest(&client));
    Ok((data, counter, c.challenge))
}

fn decode(s: &str) -> Result<Vec<u8>, PasskeyError> {
    B64.decode(s).map_err(|_| PasskeyError::Unreadable)
}

const EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];

/// How a SubjectPublicKeyInfo signs, and the key inside it.
fn algorithm(spki: &[u8]) -> Result<(&'static dyn VerificationAlgorithm, &[u8]), PasskeyError> {
    let read = || {
        let (whole, rest) = der(spki, 0x30)?;
        let (kind, after) = der(whole, 0x30)?;
        let (bits, end) = der(after, 0x03)?;
        let (oid, params) = der(kind, 0x06)?;
        // A bit string starts with the number of unused bits.
        let (&0, key) = bits.split_first()? else {
            return None;
        };
        if !rest.is_empty() || !end.is_empty() {
            return None;
        }
        let how: &'static dyn VerificationAlgorithm = match oid {
            EC if der(params, 0x06)?.0 == P256 => &signature::ECDSA_P256_SHA256_ASN1,
            RSA => &signature::RSA_PKCS1_2048_8192_SHA256,
            _ => return None,
        };
        Some((how, key))
    };
    read().ok_or(PasskeyError::Unreadable)
}

/// One DER element with this tag: its content and what follows.
fn der(data: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (&t, rest) = data.split_first()?;
    let (&first, rest) = rest.split_first()?;
    if t != tag {
        return None;
    }
    let (len, rest) = match first {
        0..=0x7f => (usize::from(first), rest),
        0x81 => (usize::from(*rest.first()?), &rest[1..]),
        0x82 => (
            usize::from(*rest.first()?) << 8 | usize::from(*rest.get(1)?),
            &rest[2..],
        ),
        _ => return None,
    };
    (rest.len() >= len).then(|| rest.split_at(len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};

    struct Device {
        pair: EcdsaKeyPair,
        spki: Vec<u8>,
    }

    impl Device {
        fn new() -> Device {
            let rng = SystemRandom::new();
            let how = &ECDSA_P256_SHA256_ASN1_SIGNING;
            let doc = EcdsaKeyPair::generate_pkcs8(how, &rng).unwrap();
            let pair = EcdsaKeyPair::from_pkcs8(how, doc.as_ref(), &rng).unwrap();
            let mut spki = vec![0x30, 0x59, 0x30, 0x13, 0x06, 0x07];
            spki.extend_from_slice(EC);
            spki.extend_from_slice(&[0x06, 0x08]);
            spki.extend_from_slice(P256);
            spki.extend_from_slice(&[0x03, 0x42, 0x00]);
            spki.extend_from_slice(pair.public_key().as_ref());
            Device { pair, spki }
        }

        fn say(&self, kind: &str, question: &str, at: (&str, &str), flags: u8, n: u32) -> Said {
            let client = format!(
                r#"{{"type":"{kind}","challenge":"{question}","origin":"{}","crossOrigin":false}}"#,
                at.1
            );
            let mut data = Sha256::digest(at.0).to_vec();
            data.push(flags);
            data.extend_from_slice(&n.to_be_bytes());
            let mut signed = data.clone();
            signed.extend_from_slice(&Sha256::digest(&client));
            let sig = self.pair.sign(&SystemRandom::new(), &signed).unwrap();
            Said {
                id: B64.encode("schlüssel"),
                client: B64.encode(client),
                data: B64.encode(data),
                signature: B64.encode(sig.as_ref()),
                key: B64.encode(&self.spki),
            }
        }
    }

    const HOME: (&str, &str) = ("wand.example", "https://wand.example");

    #[test]
    fn a_passkey_opens_only_its_own_door_and_only_once() {
        let at = Place::of("https://wand.example").unwrap();
        let (d, q) = (Device::new(), Questions::new().unwrap());
        let new = d.say("webauthn.create", &q.ask("join").unwrap(), HOME, 5, 0);
        let fresh = made(&new, &at, &q, "join").unwrap();
        assert_eq!(made(&new, &at, &q, "join").err(), Some(PasskeyError::Late));

        let get = |home, flags, n, purpose: &str| {
            let s = d.say("webauthn.get", &q.ask(purpose).unwrap(), home, flags, n);
            used(&s, &at, &q, "login", &fresh.key, 3)
        };
        assert_eq!(get(HOME, 5, 4, "login"), Ok(4));
        assert_eq!(get(HOME, 5, 3, "login"), Err(PasskeyError::Wrong), "copied");
        assert_eq!(get(HOME, 1, 4, "login"), Err(PasskeyError::Unverified));
        assert_eq!(
            get(HOME, 5, 4, "add 7"),
            Err(PasskeyError::Late),
            "other purpose"
        );
        let phish = ("wand.example", "https://wand.example.evil.example");
        assert_eq!(get(phish, 5, 4, "login"), Err(PasskeyError::Elsewhere));
        let other = ("evil.example", "https://wand.example");
        assert_eq!(get(other, 5, 4, "login"), Err(PasskeyError::Elsewhere));

        // The same answer twice, and a question we never asked.
        let s = d.say("webauthn.get", &q.ask("login").unwrap(), HOME, 5, 4);
        let again = |q: &Questions| used(&s, &at, q, "login", &fresh.key, 3);
        assert_eq!(again(&q), Ok(4));
        assert_eq!(again(&q), Err(PasskeyError::Late));
        assert_eq!(again(&Questions::new().unwrap()), Err(PasskeyError::Late));

        // Somebody else's key.
        let s = Device::new().say("webauthn.get", &q.ask("login").unwrap(), HOME, 5, 9);
        let e = used(&s, &at, &q, "login", &fresh.key, 0);
        assert_eq!(e, Err(PasskeyError::Wrong));
        // A creation is no login.
        let s = d.say("webauthn.create", &q.ask("login").unwrap(), HOME, 5, 9);
        assert!(used(&s, &at, &q, "login", &fresh.key, 0).is_err());
    }

    #[test]
    fn broken_keys_do_no_harm() {
        let good = Device::new().spki;
        for i in 0..good.len() {
            let _ = algorithm(&good[..i]);
            assert!(algorithm(&good[..i]).is_err());
        }
        assert!(algorithm(&[0x30, 0x82]).is_err());
        assert!(algorithm(&[0x30, 0x81]).is_err());
    }

    #[test]
    fn passkeys_need_a_name_and_a_safe_line() {
        assert!(Place::of("http://localhost:4277").is_some());
        assert!(Place::of("https://192.168.0.2").is_none());
        assert!(Place::of("http://wand.example").is_none());
    }
}
