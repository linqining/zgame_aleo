//! One-time Aleo wallet authentication used by the public game API.
//!
//! This module verifies the exact UTF-8 challenge bytes with snarkVM network
//! types and issues a short, HMAC-authenticated session. It never receives an
//! account private key and does not treat a wallet connection as authority for
//! an in-game transition; actor-bound relation statements are signed
//! separately at admission.

use std::{
    collections::HashMap,
    str::FromStr,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use snarkvm_console::{
    account::{Address, Signature},
    network::{MainnetV0, Network, TestnetV0},
    prelude::{FromBytes, ToBytes},
};
use thiserror::Error;

const SESSION_VERSION: &str = "zgame-aleo/session-v1";
pub const CHALLENGE_TTL_SECONDS: u64 = 5 * 60;
pub const SESSION_TTL_SECONDS: u64 = 24 * 60 * 60;
const MAX_CHALLENGES: usize = 10_000;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AleoNetwork {
    Testnet,
    Mainnet,
    /// Local deterministic browser tests only; never accepted by a real
    /// network configuration or sent to an Aleo RPC endpoint.
    Mock,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AuthError {
    #[error("wallet authentication audience is empty")]
    EmptyAudience,
    #[error("wallet session secret must contain at least 32 bytes")]
    WeakSecret,
    #[error("wallet challenge capacity is exhausted")]
    Capacity,
    #[error("wallet address is invalid for the configured Aleo network")]
    InvalidAddress,
    #[error("wallet challenge is missing, expired, already used, or does not match")]
    InvalidChallenge,
    #[error("Aleo wallet signature verification failed")]
    InvalidSignature,
    #[error("wallet session is malformed or has an invalid authenticator")]
    InvalidSession,
    #[error("wallet session is expired or has the wrong audience")]
    ExpiredSession,
    #[error("wallet authentication state lock is poisoned")]
    Poisoned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChallengeResponse {
    pub address: String,
    pub nonce: String,
    pub statement: String,
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRequest {
    pub address: String,
    pub nonce: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionResponse {
    pub token: String,
    pub address: String,
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionClaims {
    pub version: u8,
    pub address: String,
    pub audience: String,
    pub expires_at: u64,
}

#[derive(Debug, Clone)]
struct PendingChallenge {
    nonce: String,
    expires_at: u64,
}

pub struct WalletAuth {
    network: AleoNetwork,
    audience: String,
    secret: Vec<u8>,
    challenges: Mutex<HashMap<String, PendingChallenge>>,
}

impl WalletAuth {
    pub fn new(
        network: AleoNetwork,
        audience: impl Into<String>,
        secret: impl Into<Vec<u8>>,
    ) -> Result<Self, AuthError> {
        let audience = audience.into();
        let secret = secret.into();
        if audience.trim().is_empty() {
            return Err(AuthError::EmptyAudience);
        }
        if secret.len() < 32 {
            return Err(AuthError::WeakSecret);
        }
        Ok(Self {
            network,
            audience,
            secret,
            challenges: Mutex::new(HashMap::new()),
        })
    }

    pub const fn network(&self) -> AleoNetwork {
        self.network
    }

    pub fn challenge(&self, address: &str) -> Result<ChallengeResponse, AuthError> {
        self.challenge_at(address, now_seconds())
    }

    pub fn challenge_at(&self, address: &str, now: u64) -> Result<ChallengeResponse, AuthError> {
        let address = canonical_address(address, self.network)?;
        let expires_at = now.saturating_add(CHALLENGE_TTL_SECONDS);
        let nonce = random_nonce();
        let statement = challenge_statement(&self.audience, &address, &nonce, expires_at);
        let mut challenges = self.challenges.lock().map_err(|_| AuthError::Poisoned)?;
        challenges.retain(|_, pending| pending.expires_at > now);
        if challenges.len() >= MAX_CHALLENGES && !challenges.contains_key(&address) {
            return Err(AuthError::Capacity);
        }
        challenges.insert(
            address.clone(),
            PendingChallenge {
                nonce: nonce.clone(),
                expires_at,
            },
        );
        Ok(ChallengeResponse {
            address,
            nonce,
            statement,
            expires_at,
        })
    }

    pub fn create_session(&self, request: SessionRequest) -> Result<SessionResponse, AuthError> {
        self.create_session_at(request, now_seconds())
    }

    pub fn create_session_at(
        &self,
        request: SessionRequest,
        now: u64,
    ) -> Result<SessionResponse, AuthError> {
        let address = canonical_address(&request.address, self.network)?;
        let pending = self
            .challenges
            .lock()
            .map_err(|_| AuthError::Poisoned)?
            .remove(&address)
            .ok_or(AuthError::InvalidChallenge)?;
        if pending.expires_at <= now || pending.nonce != request.nonce {
            return Err(AuthError::InvalidChallenge);
        }
        let statement =
            challenge_statement(&self.audience, &address, &pending.nonce, pending.expires_at);
        if !verify_wallet_signature(
            self.network,
            &address,
            &request.signature,
            statement.as_bytes(),
            &pending.nonce,
        ) {
            return Err(AuthError::InvalidSignature);
        }
        let claims = SessionClaims {
            version: 1,
            address: address.clone(),
            audience: self.audience.clone(),
            expires_at: now.saturating_add(SESSION_TTL_SECONDS),
        };
        Ok(SessionResponse {
            token: encode_session(&claims, &self.secret)?,
            address,
            expires_at: claims.expires_at,
        })
    }

    pub fn authorize(&self, token: &str) -> Result<SessionClaims, AuthError> {
        self.authorize_at(token, now_seconds())
    }

    pub fn authorize_at(&self, token: &str, now: u64) -> Result<SessionClaims, AuthError> {
        let claims = decode_session(token, &self.secret)?;
        if claims.version != 1
            || claims.audience != self.audience
            || claims.expires_at <= now
            || canonical_address(&claims.address, self.network).as_deref()
                != Ok(claims.address.as_str())
        {
            return Err(AuthError::ExpiredSession);
        }
        Ok(claims)
    }
}

pub fn challenge_statement(audience: &str, address: &str, nonce: &str, expires_at: u64) -> String {
    format!(
        "{SESSION_VERSION}\naudience={audience}\naddress={address}\nnonce={nonce}\nexpires_at={expires_at}"
    )
}

fn canonical_address(value: &str, network: AleoNetwork) -> Result<String, AuthError> {
    match network {
        AleoNetwork::Mainnet => Address::<MainnetV0>::from_str(value)
            .map(|address| address.to_string())
            .map_err(|_| AuthError::InvalidAddress),
        AleoNetwork::Testnet => Address::<TestnetV0>::from_str(value)
            .map(|address| address.to_string())
            .map_err(|_| AuthError::InvalidAddress),
        AleoNetwork::Mock => {
            let name = value.strip_prefix("mock:").unwrap_or_default();
            if name.is_empty()
                || name.len() > 64
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            {
                return Err(AuthError::InvalidAddress);
            }
            Ok(format!("mock:{name}"))
        }
    }
}

fn verify_wallet_signature(
    network: AleoNetwork,
    address: &str,
    signature: &str,
    statement: &[u8],
    nonce: &str,
) -> bool {
    match network {
        AleoNetwork::Mainnet => Address::<MainnetV0>::from_str(address)
            .ok()
            .zip(canonical_signature::<MainnetV0>(signature))
            .is_some_and(|(address, signature)| signature.verify_bytes(&address, statement)),
        AleoNetwork::Testnet => Address::<TestnetV0>::from_str(address)
            .ok()
            .zip(canonical_signature::<TestnetV0>(signature))
            .is_some_and(|(address, signature)| signature.verify_bytes(&address, statement)),
        AleoNetwork::Mock => signature == format!("mock-signature:{nonce}"),
    }
}

/// Convert a browser-wallet signature to canonical Aleo `sign1...` text.
///
/// Wallet adapters may return the canonical text encoded as UTF-8 or the
/// underlying snarkVM little-endian bytes. The latter must cross HTTP using
/// `signbytes:<hex>`. Decoding is deliberately strict: the supplied bytes must
/// round-trip exactly through snarkVM before they are accepted.
pub fn canonical_wallet_signature(network: AleoNetwork, value: &str) -> Result<String, AuthError> {
    match network {
        AleoNetwork::Mainnet => canonical_signature::<MainnetV0>(value)
            .map(|signature| signature.to_string())
            .ok_or(AuthError::InvalidSignature),
        AleoNetwork::Testnet => canonical_signature::<TestnetV0>(value)
            .map(|signature| signature.to_string())
            .ok_or(AuthError::InvalidSignature),
        AleoNetwork::Mock if value.starts_with("mock-") => Ok(value.into()),
        AleoNetwork::Mock => Err(AuthError::InvalidSignature),
    }
}

fn canonical_signature<N: Network>(value: &str) -> Option<Signature<N>> {
    if let Ok(signature) = Signature::<N>::from_str(value) {
        return Some(signature);
    }
    let bytes = hex::decode(value.strip_prefix("signbytes:")?).ok()?;
    let signature = Signature::<N>::from_bytes_le(&bytes).ok()?;
    (signature.to_bytes_le().ok()? == bytes).then_some(signature)
}

fn random_nonce() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn encode_session(claims: &SessionClaims, secret: &[u8]) -> Result<String, AuthError> {
    let bytes = serde_json::to_vec(claims).map_err(|_| AuthError::InvalidSession)?;
    let payload = URL_SAFE_NO_PAD.encode(bytes);
    let mut mac = HmacSha256::new_from_slice(secret).map_err(|_| AuthError::InvalidSession)?;
    mac.update(payload.as_bytes());
    Ok(format!(
        "{payload}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    ))
}

fn decode_session(token: &str, secret: &[u8]) -> Result<SessionClaims, AuthError> {
    let (payload, signature) = token.split_once('.').ok_or(AuthError::InvalidSession)?;
    let signature = URL_SAFE_NO_PAD
        .decode(signature)
        .map_err(|_| AuthError::InvalidSession)?;
    let mut mac = HmacSha256::new_from_slice(secret).map_err(|_| AuthError::InvalidSession)?;
    mac.update(payload.as_bytes());
    mac.verify_slice(&signature)
        .map_err(|_| AuthError::InvalidSession)?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|_| AuthError::InvalidSession)?;
    serde_json::from_slice(&bytes).map_err(|_| AuthError::InvalidSession)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snarkvm_console::account::PrivateKey;
    use snarkvm_console::prelude::TestRng;

    #[test]
    fn real_testnet_signature_creates_one_shot_wallet_session() {
        let mut rng = TestRng::default();
        let private_key = PrivateKey::<TestnetV0>::new(&mut rng).unwrap();
        let address = Address::try_from(&private_key).unwrap().to_string();
        let auth =
            WalletAuth::new(AleoNetwork::Testnet, "http://localhost:4173", [7u8; 32]).unwrap();
        let challenge = auth.challenge_at(&address, 1_000).unwrap();
        let signature = private_key
            .sign_bytes(challenge.statement.as_bytes(), &mut rng)
            .unwrap()
            .to_string();
        let session = auth
            .create_session_at(
                SessionRequest {
                    address: address.clone(),
                    nonce: challenge.nonce.clone(),
                    signature: signature.clone(),
                },
                1_001,
            )
            .unwrap();
        assert_eq!(
            auth.authorize_at(&session.token, 1_002).unwrap().address,
            address
        );
        assert!(
            auth.create_session_at(
                SessionRequest {
                    address: session.address,
                    nonce: challenge.nonce,
                    signature,
                },
                1_002,
            )
            .is_err()
        );
    }

    #[test]
    fn raw_snarkvm_signature_transport_is_canonicalized_strictly() {
        let mut rng = TestRng::default();
        let private_key = PrivateKey::<TestnetV0>::new(&mut rng).unwrap();
        let signature = private_key.sign_bytes(b"action-auth", &mut rng).unwrap();
        let raw = format!(
            "signbytes:{}",
            hex::encode(signature.to_bytes_le().unwrap())
        );
        assert_eq!(
            canonical_wallet_signature(AleoNetwork::Testnet, &raw).unwrap(),
            signature.to_string()
        );
        assert!(canonical_wallet_signature(AleoNetwork::Testnet, "signbytes:00").is_err());
    }

    #[test]
    fn mock_mode_is_explicit_and_session_authenticator_rejects_tampering() {
        let auth = WalletAuth::new(AleoNetwork::Mock, "local-e2e", [9u8; 32]).unwrap();
        let challenge = auth.challenge_at("mock:alice", 2_000).unwrap();
        let session = auth
            .create_session_at(
                SessionRequest {
                    address: challenge.address,
                    nonce: challenge.nonce.clone(),
                    signature: format!("mock-signature:{}", challenge.nonce),
                },
                2_001,
            )
            .unwrap();
        let mut tampered = session.token.into_bytes();
        tampered[0] = if tampered[0] == b'A' { b'B' } else { b'A' };
        assert!(
            auth.authorize_at(&String::from_utf8(tampered).unwrap(), 2_002)
                .is_err()
        );
    }
}
