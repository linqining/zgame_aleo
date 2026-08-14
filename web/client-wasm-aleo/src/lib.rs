//! Browser bindings for the Aleo-native BLS12-377 mental-poker protocol.
//!
//! This package links only `aleo-mental-poker`, so no BLS12-381, foreign-chain
//! serializer, or `blst` C dependency reaches the Aleo browser output.

use borsh::BorshDeserialize;
use aleo_mental_poker::{
    AleoCiphertext, AleoGroup, AleoProtocolContext, AleoProtocolPlayer, AleoProtocolProofBundle,
};
use rand_core::OsRng;
use wasm_bindgen::prelude::*;

fn context_from_hex(encoded: &str) -> Result<AleoProtocolContext, JsValue> {
    let bytes = hex::decode(encoded)
        .map_err(|error| JsValue::from_str(&format!("invalid Aleo context hex: {error}")))?;
    AleoProtocolContext::try_from_slice(&bytes).map_err(|error| {
        JsValue::from_str(&format!("invalid canonical Aleo action context: {error}"))
    })
}

fn ciphertext_from_json(encoded: &str) -> Result<AleoCiphertext, JsValue> {
    let value: serde_json::Value = serde_json::from_str(encoded).map_err(|error| {
        JsValue::from_str(&format!("Aleo ciphertext JSON parse error: {error}"))
    })?;
    let object = value
        .as_object()
        .ok_or_else(|| JsValue::from_str("Aleo ciphertext must be a JSON object"))?;
    let c1_hex = object
        .get("c1_hex")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| JsValue::from_str("Aleo ciphertext is missing c1_hex"))?;
    let c2_hex = object
        .get("c2_hex")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| JsValue::from_str("Aleo ciphertext is missing c2_hex"))?;
    Ok(AleoCiphertext {
        c1: AleoGroup::from_hex(c1_hex).map_err(|error| JsValue::from_str(&error))?,
        c2: AleoGroup::from_hex(c2_hex).map_err(|error| JsValue::from_str(&error))?,
    })
}

fn ciphertexts_from_json(encoded: &str) -> Result<Vec<AleoCiphertext>, JsValue> {
    let values: Vec<serde_json::Value> = serde_json::from_str(encoded).map_err(|error| {
        JsValue::from_str(&format!("Aleo ciphertext array JSON parse error: {error}"))
    })?;
    values
        .iter()
        .map(|value| ciphertext_from_json(&value.to_string()))
        .collect()
}

fn showdown_reveal_assignments_from_json(
    encoded: &str,
) -> Result<Vec<(u8, AleoCiphertext)>, JsValue> {
    let values: Vec<serde_json::Value> = serde_json::from_str(encoded).map_err(|error| {
        JsValue::from_str(&format!(
            "Aleo showdown reveal assignment array JSON parse error: {error}"
        ))
    })?;
    values
        .iter()
        .map(|value| {
            let object = value.as_object().ok_or_else(|| {
                JsValue::from_str("Aleo showdown reveal assignment must be a JSON object")
            })?;
            let assignment_index = object
                .get("assignment_index")
                .and_then(serde_json::Value::as_u64)
                .and_then(|value| u8::try_from(value).ok())
                .ok_or_else(|| {
                    JsValue::from_str(
                        "Aleo showdown reveal assignment is missing a u8 assignment_index",
                    )
                })?;
            let ciphertext = object.get("ciphertext").ok_or_else(|| {
                JsValue::from_str("Aleo showdown reveal assignment is missing ciphertext")
            })?;
            Ok((
                assignment_index,
                ciphertext_from_json(&ciphertext.to_string())?,
            ))
        })
        .collect()
}

/// A wallet-scoped BLS12-377 protocol player.
///
/// The `seed` is application-owned secret material derived by a wallet signing
/// flow; callers must never pass an Aleo account private key through JS.
#[wasm_bindgen]
pub struct AleoWasmClientPlayer {
    inner: AleoProtocolPlayer,
}

#[wasm_bindgen]
impl AleoWasmClientPlayer {
    #[wasm_bindgen(constructor)]
    pub fn new(seed: &str) -> Self {
        Self {
            inner: AleoProtocolPlayer::from_seed(seed.as_bytes()),
        }
    }

    pub fn public_key_hex(&self) -> Result<String, JsValue> {
        self.inner
            .public_key()
            .to_hex()
            .map_err(|error| JsValue::from_str(&error))
    }

    /// Creates a Borsh Schnorr ownership bundle for a zgame Aleo service-issued
    /// canonical action context.
    pub fn ownership_proof_borsh(&self, context_borsh_hex: &str) -> Result<String, JsValue> {
        let bundle = self
            .inner
            .ownership_proof(context_from_hex(context_borsh_hex)?, &mut OsRng)
            .map_err(|error| JsValue::from_str(&error))?;
        borsh::to_vec(&AleoProtocolProofBundle::Schnorr(bundle))
            .map(hex::encode)
            .map_err(|error| JsValue::from_str(&format!("encode Aleo Schnorr bundle: {error}")))
    }

    pub fn reveal_borsh(
        &self,
        ciphertext_json: &str,
        context_borsh_hex: &str,
    ) -> Result<String, JsValue> {
        let bundle = self
            .inner
            .reveal(
                context_from_hex(context_borsh_hex)?,
                ciphertext_from_json(ciphertext_json)?,
                &mut OsRng,
            )
            .map_err(|error| JsValue::from_str(&error))?;
        borsh::to_vec(&AleoProtocolProofBundle::Reveal(bundle))
            .map(hex::encode)
            .map_err(|error| JsValue::from_str(&format!("encode Aleo reveal bundle: {error}")))
    }

    /// Creates one v2 reveal attachment containing the token proof for every
    /// reveal-accumulator assignment currently pending on this player. Items
    /// must be sorted by `assignment_index`; the protocol accepts 1..=18.
    pub fn reveal_showdown_batch_borsh(
        &self,
        assignments_json: &str,
        context_borsh_hex: &str,
    ) -> Result<String, JsValue> {
        let assignments = showdown_reveal_assignments_from_json(assignments_json)?;
        let bundle = self
            .inner
            .reveal_showdown_batch(
                context_from_hex(context_borsh_hex)?,
                &assignments,
                &mut OsRng,
            )
            .map_err(|error| JsValue::from_str(&error))?;
        borsh::to_vec(&AleoProtocolProofBundle::ShowdownRevealBatch(bundle))
            .map(hex::encode)
            .map_err(|error| {
                JsValue::from_str(&format!(
                    "encode Aleo showdown reveal batch bundle: {error}"
                ))
            })
    }

    /// Creates the direct 52-card shuffle witness. The Borsh bytes contain
    /// private permutation/rerandomizer material and must use an authenticated
    /// action-attachment path, never a broadcast Socket.IO event.
    pub fn shuffle_borsh(
        &self,
        input_ciphertexts_json: &str,
        context_borsh_hex: &str,
    ) -> Result<String, JsValue> {
        let bundle = self
            .inner
            .shuffle(
                context_from_hex(context_borsh_hex)?,
                &ciphertexts_from_json(input_ciphertexts_json)?,
                &mut OsRng,
            )
            .map_err(|error| JsValue::from_str(&error))?;
        borsh::to_vec(&AleoProtocolProofBundle::Shuffle(bundle))
            .map(hex::encode)
            .map_err(|error| JsValue::from_str(&format!("encode Aleo shuffle bundle: {error}")))
    }

    /// Creates a v2 shuffle under the hand-wide aggregate public key. The
    /// registered player key still identifies the action actor, but it is not
    /// used as the ElGamal rerandomization key.
    pub fn shuffle_showdown_borsh(
        &self,
        input_ciphertexts_json: &str,
        aggregate_public_key_hex: &str,
        context_borsh_hex: &str,
    ) -> Result<String, JsValue> {
        let aggregate_public_key = AleoGroup::from_hex(aggregate_public_key_hex)
            .map_err(|error| JsValue::from_str(&error))?;
        let bundle = self
            .inner
            .shuffle_showdown(
                context_from_hex(context_borsh_hex)?,
                aggregate_public_key,
                &ciphertexts_from_json(input_ciphertexts_json)?,
                &mut OsRng,
            )
            .map_err(|error| JsValue::from_str(&error))?;
        borsh::to_vec(&AleoProtocolProofBundle::ShowdownShuffle(bundle))
            .map(hex::encode)
            .map_err(|error| {
                JsValue::from_str(&format!("encode Aleo showdown shuffle bundle: {error}"))
            })
    }

    /// Creates the 53-relation reconstruction DLEQ witness: relation zero
    /// binds the registered protocol key and the other 52 bind every card's
    /// reconstruction token. As with shuffle material, submit these Borsh
    /// bytes only through the authenticated action attachment route.
    pub fn reconstruct_borsh(
        &self,
        input_ciphertexts_json: &str,
        context_borsh_hex: &str,
    ) -> Result<String, JsValue> {
        let bundle = self
            .inner
            .reconstruct(
                context_from_hex(context_borsh_hex)?,
                &ciphertexts_from_json(input_ciphertexts_json)?,
                &mut OsRng,
            )
            .map_err(|error| JsValue::from_str(&error))?;
        borsh::to_vec(&AleoProtocolProofBundle::Reconstruct(bundle))
            .map(hex::encode)
            .map_err(|error| {
                JsValue::from_str(&format!("encode Aleo reconstruction bundle: {error}"))
            })
    }
}
