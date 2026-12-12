//! The Rain Bird controller's local API, and the only code that talks to it.
//!
//! The LNK WiFi module answers JSON-RPC 2.0 at `POST /stick`. Every body, both
//! ways, is sealed: `sha256(plaintext) || iv || AES-256-CBC(plaintext)`, keyed
//! by SHA-256 of the controller's PIN and zero-padded to the block size. The
//! PIN itself never crosses the wire, which is why the module's self-signed
//! certificate is accepted: a party in the middle sees only sealed bodies.
//!
//! The module serves one client at a time and locks out for 15 minutes after
//! three wrong PINs. So every request goes through one gate, spaced apart, and
//! a refusal for a wrong PIN is never retried.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aes::Aes256;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use crate::sip::{self, Command};

const BLOCK: usize = 16;
/// `sha256(plaintext)` then the IV, ahead of the ciphertext.
const HEADER: usize = 32 + BLOCK;
/// The module's answer to a wrong PIN after the third try (pyrainbird's
/// HTTP_STATUS_PASSWORD_LOCKOUT).
const LOCKED_OUT: u16 = 430;
/// JSON-RPC error codes the module uses.
const RPC_LOCKOUT: i64 = -32001;
const RPC_BUSY: i64 = -32002;
/// How long one request may take before the controller counts as not answering.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Room between two requests: the module drops a client that talks too fast.
const SPACING: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 250 });
/// Tries for a request the module says it is too busy for.
const ATTEMPTS: u32 = 4;
/// Tries for a request that got no answer. The module's TLS handshake alone
/// takes seconds, and it sometimes drops one while serving another client.
/// Every command here is safe to send twice: each sets a state, none adds to
/// one.
const UNANSWERED_ATTEMPTS: u32 = 2;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ControllerError {
    #[error(
        "the controller refused the PIN: check it in Settings, or RAINBIRD_PASSWORD if the environment sets it"
    )]
    WrongPin,
    #[error("the controller is locked out after wrong PINs; it unlocks after 15 minutes")]
    LockedOut,
    #[error("the controller is busy with another client (the Rain Bird app?)")]
    Busy,
    #[error("the controller could not be reached: {0}")]
    Unreachable(String),
    #[error("the controller refused {command} (code {reason})")]
    Refused { command: String, reason: String },
    #[error("unexpected answer from the controller: {0}")]
    Protocol(String),
}

pub(crate) struct Controller {
    http: reqwest::Client,
    url: String,
    key: [u8; 32],
    /// When the last request finished: the one gate every request passes.
    gate: Mutex<Option<Instant>>,
}

impl Controller {
    pub(crate) fn new(url: String, pin: &str) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .timeout(TIMEOUT)
            .build()?;
        Ok(Self {
            http,
            url,
            key: Sha256::digest(pin.as_bytes()).into(),
            gate: Mutex::new(None),
        })
    }

    /// Send one command and return its checked reply (hex).
    pub(crate) async fn send(&self, command: Command) -> Result<String, ControllerError> {
        let (data, length, _) = command.frame();
        let mut attempt = 0;
        loop {
            attempt += 1;
            match self
                .rpc("tunnelSip", json!({ "data": data, "length": length }))
                .await
            {
                Ok(result) => {
                    let reply = result.get("data").and_then(Value::as_str).ok_or_else(|| {
                        ControllerError::Protocol("tunnelSip reply has no data".into())
                    })?;
                    return sip::check(command, reply);
                }
                Err(ControllerError::Busy) if attempt < ATTEMPTS => {
                    tokio::time::sleep(Duration::from_secs(u64::from(attempt))).await;
                }
                Err(ControllerError::Unreachable(e)) if attempt < UNANSWERED_ATTEMPTS => {
                    tracing::debug!(error = %e, "no answer from the controller, trying again");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                Err(e) => return Err(e),
            }
        }
    }

    async fn rpc(&self, method: &str, params: Value) -> Result<Value, ControllerError> {
        // A float id from the clock, as the Rain Bird app sends.
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let request = json!({ "id": id, "jsonrpc": "2.0", "method": method, "params": params });
        let body = seal(request.to_string().as_bytes(), &self.key);

        let mut last = self.gate.lock().await;
        if let Some(at) = *last {
            let since = at.elapsed();
            if since < SPACING {
                tokio::time::sleep(SPACING - since).await;
            }
        }
        let sent = self
            .http
            .post(&self.url)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .header(reqwest::header::ACCEPT_LANGUAGE, "en")
            .body(body)
            .send()
            .await;
        let response = match sent {
            Ok(r) => r,
            Err(e) => {
                *last = Some(Instant::now());
                return Err(unanswered(&e));
            }
        };
        let status = response.status().as_u16();
        let bytes = response.bytes().await;
        *last = Some(Instant::now());
        drop(last);

        match status {
            200 => {}
            403 => return Err(ControllerError::WrongPin),
            LOCKED_OUT => return Err(ControllerError::LockedOut),
            503 => return Err(ControllerError::Busy),
            other => {
                return Err(ControllerError::Protocol(format!(
                    "HTTP {other} from the controller"
                )));
            }
        }
        let bytes = bytes.map_err(|e| unanswered(&e))?;
        let plain = open(&bytes, &self.key)?;
        let text = String::from_utf8(plain)
            .map_err(|_| ControllerError::Protocol("reply is not UTF-8".into()))?;
        let text = text.trim_end_matches(['\u{10}', '\n', '\0']).trim_end();
        let reply: Value = serde_json::from_str(text)
            .map_err(|e| ControllerError::Protocol(format!("reply is not JSON: {e}")))?;

        if let Some(error) = reply.get("error") {
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            return Err(match error.get("code").and_then(Value::as_i64) {
                Some(RPC_BUSY) => ControllerError::Busy,
                Some(RPC_LOCKOUT) => ControllerError::LockedOut,
                _ => ControllerError::Protocol(format!("controller error: {error} {message}")),
            });
        }
        reply
            .get("result")
            .cloned()
            .ok_or_else(|| ControllerError::Protocol("reply has no result".into()))
    }
}

/// `sha256(plain) || iv || AES-256-CBC(plain, zero-padded)`.
fn seal(plain: &[u8], key: &[u8; 32]) -> Vec<u8> {
    let mut iv = [0u8; BLOCK];
    getrandom::fill(&mut iv).expect("the OS random source is available");
    let mut buf = plain.to_vec();
    buf.resize(plain.len().div_ceil(BLOCK) * BLOCK, 0);
    let len = buf.len();
    let sealed = cbc::Encryptor::<Aes256>::new(key.into(), &iv.into())
        .encrypt_padded_mut::<NoPadding>(&mut buf, len)
        .expect("the buffer is a whole number of blocks");
    let mut out = Vec::with_capacity(HEADER + sealed.len());
    out.extend_from_slice(&Sha256::digest(plain));
    out.extend_from_slice(&iv);
    out.extend_from_slice(sealed);
    out
}

/// The reverse of `seal`, checking the digest. The module pads with zeros and
/// sometimes with 0x10, so the digest is tried over each trimmed form, as
/// pyrainbird does.
fn open(packet: &[u8], key: &[u8; 32]) -> Result<Vec<u8>, ControllerError> {
    if packet.len() < HEADER + BLOCK || !(packet.len() - HEADER).is_multiple_of(BLOCK) {
        return Err(ControllerError::Protocol(format!(
            "sealed reply of {} bytes",
            packet.len()
        )));
    }
    let (digest, rest) = packet.split_at(32);
    let (iv, sealed) = rest.split_at(BLOCK);
    let iv: [u8; BLOCK] = iv.try_into().expect("split at BLOCK");
    let mut buf = sealed.to_vec();
    let plain = cbc::Decryptor::<Aes256>::new(key.into(), &iv.into())
        .decrypt_padded_mut::<NoPadding>(&mut buf)
        .map_err(|_| ControllerError::Protocol("reply does not decrypt".into()))?
        .to_vec();
    let trimmed = |set: &[u8]| {
        let end = plain
            .iter()
            .rposition(|b| !set.contains(b))
            .map_or(0, |i| i + 1);
        &plain[..end]
    };
    let forms = [&plain[..], trimmed(&[0]), trimmed(&[0, 0x10])];
    if !forms.iter().any(|f| Sha256::digest(f).as_slice() == digest) {
        return Err(ControllerError::Protocol(
            "reply digest does not match".into(),
        ));
    }
    Ok(plain)
}

/// Why a request got no answer, in words a person can act on.
fn unanswered(e: &reqwest::Error) -> ControllerError {
    let why = if e.is_timeout() {
        format!(
            "no answer within {} seconds: check the address, and that the controller is on and on your network",
            TIMEOUT.as_secs()
        )
    } else if e.is_connect() {
        "nothing at that address accepted the connection: check the address and the protocol"
            .to_string()
    } else {
        e.to_string()
    };
    ControllerError::Unreachable(why)
}

#[cfg(test)]
pub(crate) mod fake;

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> [u8; 32] {
        Sha256::digest(b"123456").into()
    }

    #[test]
    fn sealed_bodies_open() {
        let body =
            br#"{"id":1.0,"jsonrpc":"2.0","method":"tunnelSip","params":{"data":"02","length":1}}"#;
        let sealed = seal(body, &key());
        assert!((sealed.len() - HEADER).is_multiple_of(BLOCK));
        assert_eq!(&sealed[..32], Sha256::digest(body).as_slice());
        let opened = open(&sealed, &key()).unwrap();
        assert!(opened.starts_with(body));
        assert!(opened[body.len()..].iter().all(|&b| b == 0));
    }

    #[test]
    fn a_different_pin_does_not_open() {
        let sealed = seal(b"{\"result\":{}}", &key());
        let other: [u8; 32] = Sha256::digest(b"654321").into();
        assert!(open(&sealed, &other).is_err());
    }

    #[test]
    fn short_packets_are_refused() {
        assert!(open(&[0u8; 40], &key()).is_err());
        assert!(open(&[0u8; HEADER + BLOCK + 3], &key()).is_err());
    }
}
