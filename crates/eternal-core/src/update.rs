//! New versions of the launcher itself.
//!
//! The server announces one in `latest.json`: a payload and its RSA-PSS signature, checked
//! with the public key that is inside the program. Nothing that is not signed is installed.
//! The announcement and the exchange of the executable are the same since version 1.0, written
//! in C++, so that version updates to this one and this one to the next.

use crate::hash::Checksum;
use crate::http;
use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pss, RsaPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Session, begin, install};

/// Where to get the launcher by hand, when it cannot exchange itself.
pub const DOWNLOAD_PAGE: &str = "https://eternal.ryanbarreto.dev/launcher/";
const LARGEST_ANNOUNCEMENT: usize = 64 * 1024;
const LARGEST_PROGRAM: u64 = 256 * 1024 * 1024;

/// Where announcements come from and the key that signs them. Only the tests of this module
/// can use others: the feature is never on in a program that is distributed.
#[cfg(not(feature = "update-test"))]
mod trust {
    pub fn server() -> String {
        "https://eternal.ryanbarreto.dev".to_owned()
    }
    pub fn key() -> String {
        include_str!("update-key.pem").to_owned()
    }
    pub fn version() -> String {
        crate::LAUNCHER_VERSION.to_owned()
    }
}

#[cfg(feature = "update-test")]
mod trust {
    pub fn server() -> String {
        std::env::var("ETERNAL_UPDATE_SERVER").expect("ETERNAL_UPDATE_SERVER")
    }
    pub fn key() -> String {
        std::fs::read_to_string(std::env::var_os("ETERNAL_UPDATE_KEY").expect("ETERNAL_UPDATE_KEY")).expect("a chave de teste")
    }
    /// Written after the end of the executable, so one build can be many versions.
    pub fn version() -> String {
        let program = std::fs::read(std::env::current_exe().expect("o próprio programa")).expect("o próprio programa");
        let end = String::from_utf8_lossy(&program[program.len().saturating_sub(64)..]).into_owned();
        end.rsplit_once("\nversion=").map_or(crate::LAUNCHER_VERSION.to_owned(), |(_, version)| version.trim().to_owned())
    }
}

/// The version of this program.
pub fn current() -> String {
    trust::version()
}

/// A version the server announced, already checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub codename: String,
    path: String,
    pub size: u64,
    sha256: String,
    /// The announcement as it came, checked again by whoever makes the exchange.
    envelope: Vec<u8>,
}

impl Release {
    /// One nobody signed, to draw the screens. The exchange refuses it.
    pub fn example(version: &str) -> Self {
        let nothing = String::new;
        Self { version: version.to_owned(), codename: nothing(), path: nothing(), size: 0, sha256: nothing(), envelope: Vec::new() }
    }

    fn url(&self) -> String {
        format!("{}{}", trust::server(), self.path)
    }

    fn checksum(&self) -> Checksum {
        Checksum::Sha256(self.sha256.clone())
    }

    /// Whether it is a later version than the one running. A version under development, such
    /// as `4.1.0-dev`, never exchanges itself.
    fn is_news(&self) -> bool {
        matches!((parse_version(&self.version), parse_version(&current())), (Some(new), Some(old)) if new > old)
    }
}

/// `4.0.1`, with no letters and no zeros on the left.
fn parse_version(text: &str) -> Option<[u16; 3]> {
    let mut parts = text.split('.').map(|part| {
        let plain = part.bytes().all(|byte| byte.is_ascii_digit()) && (part.len() == 1 || !part.starts_with('0'));
        plain.then(|| part.parse().ok())?
    });
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Envelope {
    schema_version: u32,
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    version: String,
    codename: String,
    architecture: String,
    path: String,
    size: u64,
    sha256: String,
}

/// Reads an announcement, refusing whatever this launcher's key did not sign.
fn verify(envelope: &[u8], key: &str) -> Result<Release> {
    const INVALID: &str = "O anúncio da atualização é inválido.";
    if envelope.len() > LARGEST_ANNOUNCEMENT {
        bail!(INVALID);
    }
    let Envelope { schema_version, payload, signature } = serde_json::from_slice(envelope).context(INVALID)?;
    let payload = BASE64_STANDARD.decode(payload).context(INVALID)?;
    let signature = BASE64_STANDARD.decode(signature).context(INVALID)?;
    let key = RsaPublicKey::from_public_key_pem(key).context("A chave das atualizações não pôde ser lida.")?;
    key.verify(Pss::new_with_salt::<Sha256>(32), &Sha256::digest(&payload), &signature)
        .ok()
        .context("A assinatura da atualização não é válida.")?;
    let Payload { version, codename, architecture, path, size, sha256 } = serde_json::from_slice(&payload).context(INVALID)?;
    let known = schema_version == 1
        && parse_version(&version).is_some()
        && (1..=40).contains(&codename.len())
        && codename.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && path == format!("/launcher/releases/{version}/EternalLauncher.exe")
        && (1..=LARGEST_PROGRAM).contains(&size)
        && sha256.len() == 64
        && sha256.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !known {
        bail!(INVALID);
    }
    if architecture != "x64" {
        bail!("A atualização não é compatível com este launcher.");
    }
    Ok(Release { version, codename, path, size, sha256, envelope: envelope.to_vec() })
}

/// The later version the server announces, if there is one. Elsewhere than on Windows there is
/// no program to exchange yet.
pub fn check() -> Result<Option<Release>> {
    if !cfg!(windows) || parse_version(&current()).is_none() {
        return Ok(None);
    }
    let release = verify(&http::get(&format!("{}/launcher/latest.json", trust::server()))?, &trust::key())?;
    log::debug!(target: "atualizacao", "Versão anunciada: {} {}", release.version, release.codename);
    Ok(Some(release).filter(Release::is_news))
}

#[cfg(not(windows))]
mod elsewhere {
    use super::Release;
    use crate::task::Task;
    use anyhow::{Result, bail};
    use std::ffi::OsString;

    #[derive(Default)]
    pub struct Session {
        pub warning: Option<String>,
    }

    impl Session {
        pub fn window_ready(&mut self) {}
    }

    pub fn begin(_arguments: &[OsString]) -> Result<Session, i32> {
        Ok(Session::default())
    }

    pub fn install(_release: &Release, _task: &Task) -> Result<()> {
        bail!("Neste sistema, a versão nova é instalada por fora do launcher.")
    }
}
#[cfg(not(windows))]
pub use elsewhere::{Session, begin, install};

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::RsaPrivateKey;
    use rsa::pkcs8::{EncodePublicKey, LineEnding};
    use rsa::rand_core::OsRng;
    use std::sync::OnceLock;

    fn keys() -> &'static (RsaPrivateKey, String) {
        static KEYS: OnceLock<(RsaPrivateKey, String)> = OnceLock::new();
        KEYS.get_or_init(|| {
            let private = RsaPrivateKey::new(&mut OsRng, 2048).unwrap();
            let public = private.to_public_key().to_public_key_pem(LineEnding::LF).unwrap();
            (private, public)
        })
    }

    fn signed(payload: &str) -> Vec<u8> {
        let signature = keys().0.sign_with_rng(&mut OsRng, Pss::new_with_salt::<Sha256>(32), &Sha256::digest(payload)).unwrap();
        let (payload, signature) = (BASE64_STANDARD.encode(payload), BASE64_STANDARD.encode(signature));
        serde_json::json!({"schemaVersion": 1, "payload": payload, "signature": signature}).to_string().into_bytes()
    }

    fn payload(version: &str) -> String {
        let hash = "a".repeat(64);
        format!(
            r#"{{"version":"{version}","codename":"Chama","architecture":"x64","path":"/launcher/releases/{version}/EternalLauncher.exe","size":10,"sha256":"{hash}"}}"#
        )
    }

    #[test]
    fn versions_are_three_plain_numbers() {
        assert_eq!(parse_version("4.0.12"), Some([4, 0, 12]));
        assert!(parse_version("4.0.0") > parse_version("3.2.6") && parse_version("4.0.10") > parse_version("4.0.9"));
        for bad in ["", "4", "4.0", "4.0.0.1", "4.0.0-dev", "04.0.0", "4.0.+1", "4..0", "4.0.65536", " 4.0.0"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_a_signed_and_complete_announcement_is_accepted() {
        let key = &keys().1;
        let release = verify(&signed(&payload("4.0.1")), key).unwrap();
        assert_eq!((release.version.as_str(), release.codename.as_str(), release.size), ("4.0.1", "Chama", 10));
        assert!(release.url().ends_with("/launcher/releases/4.0.1/EternalLauncher.exe"));

        // The announcement in use when this was written, signed by the key of the launcher.
        let published = include_bytes!("../tests/latest-3.2.6.json");
        assert_eq!(verify(published, include_str!("update-key.pem")).unwrap().version, "3.2.6");
        assert!(verify(published, key).is_err(), "outra chave");

        let mut changed: serde_json::Value = serde_json::from_slice(&signed(&payload("4.0.1"))).unwrap();
        changed["payload"] = BASE64_STANDARD.encode(payload("4.0.2")).into();
        assert!(verify(changed.to_string().as_bytes(), key).unwrap_err().to_string().contains("assinatura"));
        for bad in [
            payload("4.0"),
            payload("4.0.1").replace("releases/4.0.1", "releases/../x"),
            payload("4.0.1").replace("x64", "x86"),
            payload("4.0.1").replace(":10,", ":0,"),
            payload("4.0.1").replace("Chama", "Chama!"),
            payload("4.0.1").replace("aaa", "AAA"),
            payload("4.0.1").replace("{", "{\"extra\":1,"),
            "{}".to_owned(),
        ] {
            assert!(verify(&signed(&bad), key).is_err(), "{bad}");
        }
        assert!(verify(b"<html>", key).is_err());
    }
}
