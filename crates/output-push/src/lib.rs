//! Notifications on phones and computers by Web Push. Seals a message so that only the browser
//! it is for can read it (RFC 8291), and signs the request, so that the push service knows who
//! is sending (RFC 8292). No I/O: the server sends what this makes.

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD as B64};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_128_GCM};
use ring::agreement::{agree_ephemeral, EphemeralPrivateKey, UnparsedPublicKey, ECDH_P256};
use ring::hkdf::{KeyType, Salt, HKDF_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};

/// Every message is filled up to this, so its length says nothing about what is in it.
const FILLED: usize = 2048;
/// Longer ones are not taken.
pub const MOST: usize = FILLED - 1;
/// An uncompressed point on the curve.
const POINT: usize = 65;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Error {
    #[error("not a key")]
    Key,
    #[error("the message is too long")]
    TooLong,
    #[error("no random numbers")]
    Random,
}

/// The keys a browser hands out with its address at the push service.
#[derive(Debug, Clone, PartialEq)]
pub struct Reader {
    point: Vec<u8>,
    auth: Vec<u8>,
}

impl Reader {
    /// `p256dh` and `auth` as the browser writes them.
    pub fn new(p256dh: &str, auth: &str) -> Result<Reader, Error> {
        let read = |s: &str| B64.decode(s.trim_end_matches('=')).map_err(|_| Error::Key);
        let (point, auth) = (read(p256dh)?, read(auth)?);
        if point.len() != POINT || point[0] != 4 || auth.len() != 16 {
            return Err(Error::Key);
        }
        Ok(Reader { point, auth })
    }
}

/// The body of a request with `Content-Encoding: aes128gcm`.
pub fn seal(to: &Reader, message: &[u8]) -> Result<Vec<u8>, Error> {
    let random = SystemRandom::new();
    let mut salt = [0; 16];
    random.fill(&mut salt).map_err(|_| Error::Random)?;
    let own = EphemeralPrivateKey::generate(&ECDH_P256, &random).map_err(|_| Error::Random)?;
    let public = own.compute_public_key().map_err(|_| Error::Random)?;
    let theirs = UnparsedPublicKey::new(&ECDH_P256, &to.point);
    agree_ephemeral(own, &theirs, |shared| {
        seal_with(to, shared, public.as_ref(), salt, message)
    })
    // Not every 65 bytes are a point on the curve.
    .map_err(|_| Error::Key)?
}

struct Len(usize);

impl KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive<const N: usize>(salt: &[u8], secret: &[u8], info: &[&[u8]]) -> Result<[u8; N], Error> {
    let mut out = [0; N];
    Salt::new(HKDF_SHA256, salt)
        .extract(secret)
        .expand(info, Len(N))
        .and_then(|okm| okm.fill(&mut out))
        .map_err(|_| Error::Key)?;
    Ok(out)
}

/// Key and nonce for one message.
fn keys(
    to: &Reader,
    shared: &[u8],
    public: &[u8],
    salt: &[u8],
) -> Result<([u8; 16], [u8; 12]), Error> {
    let info: [&[u8]; 3] = [b"WebPush: info\0", &to.point, public];
    let secret: [u8; 32] = derive(&to.auth, shared, &info)?;
    Ok((
        derive(salt, &secret, &[b"Content-Encoding: aes128gcm\0"])?,
        derive(salt, &secret, &[b"Content-Encoding: nonce\0"])?,
    ))
}

fn seal_with(
    to: &Reader,
    shared: &[u8],
    public: &[u8],
    salt: [u8; 16],
    message: &[u8],
) -> Result<Vec<u8>, Error> {
    if message.len() > MOST {
        return Err(Error::TooLong);
    }
    let (key, nonce) = keys(to, shared, public, &salt)?;
    let mut text = message.to_vec();
    // The last and only record. Zeros after it are left out by whoever reads it.
    text.push(2);
    text.resize(FILLED, 0);
    let key = UnboundKey::new(&AES_128_GCM, &key).map_err(|_| Error::Key)?;
    LessSafeKey::new(key)
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut text)
        .map_err(|_| Error::Key)?;
    let mut out = salt.to_vec();
    out.extend(4096_u32.to_be_bytes());
    out.push(POINT as u8);
    out.extend(public);
    out.extend(text);
    Ok(out)
}

/// The key pair by which push services know this instance. Browsers only take messages signed
/// with the one they were given when somebody agreed.
pub struct Sender(EcdsaKeyPair);

impl Sender {
    /// A new pair, to be kept.
    pub fn draw() -> Result<Vec<u8>, Error> {
        let random = SystemRandom::new();
        EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &random)
            .map(|d| d.as_ref().to_vec())
            .map_err(|_| Error::Random)
    }

    pub fn read(kept: &[u8]) -> Result<Sender, Error> {
        let random = SystemRandom::new();
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, kept, &random)
            .map(Sender)
            .map_err(|_| Error::Key)
    }

    /// For the browser.
    pub fn key(&self) -> String {
        B64.encode(self.0.public_key())
    }

    /// The `Authorization` header. `service` is the origin of the push service, `about` an
    /// address that says who is sending, `until` a time less than a day ahead.
    pub fn sign(&self, service: &str, about: &str, until: i64) -> Result<String, Error> {
        let head = B64.encode(r#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = serde_json::json!({"aud": service, "exp": until, "sub": about});
        let text = format!("{head}.{}", B64.encode(claims.to_string()));
        let random = SystemRandom::new();
        let signed = self.0.sign(&random, text.as_bytes());
        let signed = B64.encode(signed.map_err(|_| Error::Random)?);
        Ok(format!("vapid t={text}.{signed}, k={}", self.key()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{UnparsedPublicKey as Signed, ECDSA_P256_SHA256_FIXED};

    /// The example in appendix A of RFC 8291.
    #[test]
    fn keys_are_those_of_the_standard() {
        let to = Reader::new(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
            "BTBZMqHH6r4Tts7J_aSIgg",
        )
        .unwrap();
        let read = |s| B64.decode(s).unwrap();
        let (key, nonce) = keys(
            &to,
            &read("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs"),
            &read("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"),
            &read("DGv6ra1nlYgDCS1FRnbzlw"),
        )
        .unwrap();
        assert_eq!(B64.encode(key), "oIhVW04MRdy2XN9CiKLxTg");
        assert_eq!(B64.encode(nonce), "4h_95klXJ5E_qnoN");
    }

    #[test]
    fn only_the_browser_reads_it() {
        let random = SystemRandom::new();
        let browser = EphemeralPrivateKey::generate(&ECDH_P256, &random).unwrap();
        let point = B64.encode(browser.compute_public_key().unwrap());
        let to = Reader::new(&point, &B64.encode([7; 16])).unwrap();
        let sealed = seal(&to, "Fällt aus".as_bytes()).unwrap();
        assert_eq!(sealed.len(), seal(&to, b"").unwrap().len(), "same length");
        assert!(sealed.len() <= 4096);

        let (salt, public) = (&sealed[..16], &sealed[21..21 + POINT]);
        let theirs = UnparsedPublicKey::new(&ECDH_P256, public);
        let (key, nonce) =
            agree_ephemeral(browser, &theirs, |s| keys(&to, s, public, salt).unwrap()).unwrap();
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).unwrap());
        let mut text = sealed[21 + POINT..].to_vec();
        let nonce = Nonce::assume_unique_for_key(nonce);
        let open = key.open_in_place(nonce, Aad::empty(), &mut text).unwrap();
        let end = open.iter().rposition(|b| *b != 0).unwrap();
        assert_eq!((&open[..end], open[end]), ("Fällt aus".as_bytes(), 2));
    }

    #[test]
    fn what_is_no_key_is_refused() {
        let point = B64.encode([[4].as_slice(), &[1; 64]].concat());
        let auth = B64.encode([1; 16]);
        assert_eq!(Reader::new("", &auth), Err(Error::Key));
        assert_eq!(Reader::new(&point, "abc"), Err(Error::Key));
        // Looks like a point, but is not on the curve.
        let off = Reader::new(&point, &auth).unwrap();
        assert_eq!(seal(&off, b"x"), Err(Error::Key));
        assert_eq!(seal(&off, &[0; FILLED]), Err(Error::Key));
    }

    #[test]
    fn requests_are_signed() {
        let sender = Sender::read(&Sender::draw().unwrap()).unwrap();
        let all = sender
            .sign("https://push.example", "https://instanz.example", 99)
            .unwrap();
        let (token, key) = all
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(key, sender.key());
        let (text, signed) = token.rsplit_once('.').unwrap();
        Signed::new(&ECDSA_P256_SHA256_FIXED, B64.decode(key).unwrap())
            .verify(text.as_bytes(), &B64.decode(signed).unwrap())
            .unwrap();
        let claims = B64.decode(text.split_once('.').unwrap().1).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&claims).unwrap();
        assert_eq!(claims["aud"], "https://push.example");
        assert_eq!(claims["exp"], 99);
    }
}
