//! Concrete snarkVM 4.7.3 execution adapter.
//!
//! This crate never constructs a VM, opens ledger storage, generates a key, or
//! chooses an RPC endpoint. Production code must inject a VM synchronized to
//! the target Aleo network, a fee policy, and the executor account key. Player
//! authority is a separate one-shot signature over the exact Leo statement.
//! `VM::execute` performs an Aleo execution proof and
//! can therefore be expensive; ordinary coordinator tests do not call it.

use std::{marker::PhantomData, str::FromStr};

use aleo_coordinator::{
    ALEO_VARUNA_PROOF_BYTES, ActorAuthorization, ActorAuthorizationVerifier, AleoExecutionArgument,
    AleoExecutionRequest, AleoExecutionSigner, AleoRpc, LeoPublicStatement, ProvingPayload,
    SignedTransaction,
};
use aleo_finality::{
    AleoExecutionStatus, AleoFinalityObservation, AleoTableHead, Digest, LogicalHead,
};
use snarkvm_console::{
    account::{Address, PrivateKey, Signature},
    network::Network,
    prelude::{CryptoRng, FromBytes, Rng, ToBytes, ToField},
    program::{Identifier, Literal, Plaintext, ProgramID, Record, ToFields, Value},
    types::Field,
};
use snarkvm_ledger_store::ConsensusStorage;
use snarkvm_synthesizer::VM;
use snarkvm_synthesizer_program::FinalizeOperation;
use snarkvm_utilities::{ToBits, ToBytes as UtilityToBytes};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("invalid Aleo execution request: {0}")]
    InvalidRequest(String),
    #[error("snarkVM execution failed: {0}")]
    Execution(String),
    #[error("Aleo encoding failed: {0}")]
    Encoding(String),
}

pub type Result<T> = std::result::Result<T, RuntimeError>;

pub const ALEO_STATE_PROGRAM: &str = "zgame_poker_state_v1.aleo";
pub const ALEO_TABLE_HEAD_MAPPING: &str = "table_head";

pub fn actor_address_binding<N: Network>(private_key: &PrivateKey<N>) -> Result<(String, Digest)> {
    let address = Address::try_from(private_key)
        .map_err(|error| RuntimeError::Encoding(error.to_string()))?;
    let address_field = field_digest(
        address
            .to_field()
            .map_err(|error| RuntimeError::Encoding(error.to_string()))?,
    )?;
    Ok((address.to_string(), address_field))
}

/// Sign the exact Leo array value consumed by `sign.verify` in the betting
/// wrapper. Aleo arrays are signed through `Value::to_fields`; signing the raw
/// statement fields would use a different message encoding and fail on-chain.
pub fn sign_actor_authorization<N, R>(
    private_key: &PrivateKey<N>,
    statement: &LeoPublicStatement,
    rng: &mut R,
) -> Result<ActorAuthorization>
where
    N: Network,
    R: Rng + CryptoRng,
{
    let (address, address_field) = actor_address_binding(private_key)?;
    let message = statement_message::<N>(statement)?;
    let signature = private_key
        .sign(&message, rng)
        .map_err(|error| RuntimeError::Encoding(error.to_string()))?;
    Ok(ActorAuthorization {
        address,
        address_field,
        signature: signature.to_string(),
    })
}

/// Build and sign an actor-bound authorization only after the exact statement
/// actor slot has been populated from the same private key.
pub fn sign_bound_actor_authorization<N, R>(
    private_key: &PrivateKey<N>,
    statement: &LeoPublicStatement,
    actor_statement_index: u16,
    rng: &mut R,
) -> Result<ActorAuthorization>
where
    N: Network,
    R: Rng + CryptoRng,
{
    let (_, address_field) = actor_address_binding(private_key)?;
    let statement_actor = statement
        .fields
        .get(usize::from(actor_statement_index))
        .ok_or_else(|| {
            RuntimeError::InvalidRequest("actor index escapes the complete Leo statement".into())
        })?;
    if statement_actor != &address_field {
        return Err(RuntimeError::InvalidRequest(
            "Leo statement actor slot does not match the signing key".into(),
        ));
    }
    sign_actor_authorization(private_key, statement, rng)
}

/// Verify an admission-time authorization before spending proving capacity.
/// Leo repeats the same verification inside `finalize`, so this is an early
/// rejection optimization rather than a replacement for the on-chain check.
pub fn verify_actor_authorization<N: Network>(
    authorization: &ActorAuthorization,
    statement: &LeoPublicStatement,
) -> Result<()> {
    let address = Address::<N>::from_str(&authorization.address)
        .map_err(|error| RuntimeError::InvalidRequest(error.to_string()))?;
    let address_field = field_digest(
        address
            .to_field()
            .map_err(|error| RuntimeError::InvalidRequest(error.to_string()))?,
    )?;
    if address_field != authorization.address_field {
        return Err(RuntimeError::InvalidRequest(
            "actor address field differs from its canonical Aleo address".into(),
        ));
    }
    let signature = Signature::<N>::from_str(&authorization.signature)
        .map_err(|error| RuntimeError::InvalidRequest(error.to_string()))?;
    let message = statement_message::<N>(statement)?;
    if !signature.verify(&address, &message) {
        return Err(RuntimeError::InvalidRequest(
            "actor signature does not authenticate the complete Leo statement".into(),
        ));
    }
    Ok(())
}

pub fn verify_proving_payload_actor_authorization<N: Network>(
    payload: &ProvingPayload,
) -> Result<()> {
    match (
        payload.relation.actor_statement_index(),
        payload.actor_authorization.as_ref(),
    ) {
        (Some(index), Some(authorization)) => {
            let actor_field = payload
                .parent_statement
                .fields
                .get(usize::from(index))
                .ok_or_else(|| {
                    RuntimeError::InvalidRequest(
                        "actor index escapes the complete Leo statement".into(),
                    )
                })?;
            if actor_field != &authorization.address_field {
                return Err(RuntimeError::InvalidRequest(
                    "actor address differs from the proof-bound statement".into(),
                ));
            }
            verify_actor_authorization::<N>(authorization, &payload.parent_statement)
        }
        (Some(_), None) => Err(RuntimeError::InvalidRequest(
            "actor-bound proving payload has no one-shot authorization".into(),
        )),
        (None, Some(_)) => Err(RuntimeError::InvalidRequest(
            "permissionless proving payload carries unexpected actor authorization".into(),
        )),
        (None, None) => Ok(()),
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SnarkVmActorAuthorizationVerifier<N: Network>(PhantomData<N>);

impl<N: Network> SnarkVmActorAuthorizationVerifier<N> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<N: Network> ActorAuthorizationVerifier for SnarkVmActorAuthorizationVerifier<N> {
    fn verify_actor_authorization(
        &self,
        payload: &ProvingPayload,
    ) -> std::result::Result<(), String> {
        verify_proving_payload_actor_authorization::<N>(payload).map_err(|error| error.to_string())
    }
}

fn statement_message<N: Network>(statement: &LeoPublicStatement) -> Result<Vec<Field<N>>> {
    let value = argument_value::<N>(&AleoExecutionArgument::FieldArray(statement.fields.clone()))?;
    value
        .to_fields()
        .map_err(|error| RuntimeError::InvalidRequest(error.to_string()))
}

/// Network transport stays outside the ledger observer. Implementations may
/// use an authenticated node RPC, a validator mempool, or a local snarkOS
/// endpoint, but retries must submit the exact persisted transaction bytes.
pub trait ExactTransactionBroadcaster {
    fn broadcast_exact(&mut self, transaction: &[u8]) -> std::result::Result<(), String>;
}

/// Aleo RPC backed by an already synchronized canonical snarkVM ledger.
///
/// Transaction status, canonical block identity, state root, and historical
/// `table_head` are all read from one ledger. The adapter never combines a
/// historical inclusion result with a latest-state mapping query.
pub struct LocalLedgerAleoRpc<'a, N, C, B>
where
    N: Network,
    C: ConsensusStorage<N>,
    B: ExactTransactionBroadcaster,
{
    vm: &'a VM<N, C>,
    broadcaster: B,
    minimum_confirmations: u32,
    state_program: ProgramID<N>,
    table_head_mapping: Identifier<N>,
}

impl<'a, N, C, B> LocalLedgerAleoRpc<'a, N, C, B>
where
    N: Network,
    C: ConsensusStorage<N>,
    B: ExactTransactionBroadcaster,
{
    pub fn new(vm: &'a VM<N, C>, broadcaster: B, minimum_confirmations: u32) -> Result<Self> {
        if minimum_confirmations == 0 {
            return Err(RuntimeError::InvalidRequest(
                "minimum Aleo confirmation depth must be nonzero".into(),
            ));
        }
        Ok(Self {
            vm,
            broadcaster,
            minimum_confirmations,
            state_program: ProgramID::from_str(ALEO_STATE_PROGRAM)
                .map_err(|error| RuntimeError::InvalidRequest(error.to_string()))?,
            table_head_mapping: Identifier::from_str(ALEO_TABLE_HEAD_MAPPING)
                .map_err(|error| RuntimeError::InvalidRequest(error.to_string()))?,
        })
    }

    pub const fn minimum_confirmations(&self) -> u32 {
        self.minimum_confirmations
    }

    pub const fn broadcaster(&self) -> &B {
        &self.broadcaster
    }

    pub fn broadcaster_mut(&mut self) -> &mut B {
        &mut self.broadcaster
    }

    fn observe(
        &self,
        transaction_id: &str,
        table_id: Digest,
    ) -> Result<Option<AleoFinalityObservation>> {
        let transaction_id = N::TransactionID::from_str(transaction_id)
            .map_err(|_| RuntimeError::InvalidRequest("invalid Aleo transaction ID".into()))?;
        let block_store = self.vm.block_store();
        let Some(block_hash) = block_store
            .find_block_hash(&transaction_id)
            .map_err(|error| RuntimeError::Execution(error.to_string()))?
        else {
            return Ok(None);
        };
        let block_height = block_store
            .get_block_height(&block_hash)
            .map_err(|error| RuntimeError::Execution(error.to_string()))?
            .ok_or_else(|| RuntimeError::Execution("transaction block has no height".into()))?;
        let canonical_hash = block_store
            .get_block_hash(block_height)
            .map_err(|error| RuntimeError::Execution(error.to_string()))?
            .ok_or_else(|| RuntimeError::Execution("canonical block height has no hash".into()))?;
        if canonical_hash != block_hash {
            return Err(RuntimeError::Execution(
                "transaction block is not canonical at its recorded height".into(),
            ));
        }
        let current_height = block_store.current_block_height();
        let confirmation_depth = current_height
            .checked_sub(block_height)
            .and_then(|distance| distance.checked_add(1))
            .ok_or_else(|| RuntimeError::Execution("invalid ledger confirmation depth".into()))?;
        if confirmation_depth < self.minimum_confirmations {
            return Ok(None);
        }
        let state_root = block_store
            .get_state_root(block_height)
            .map_err(|error| RuntimeError::Execution(error.to_string()))?
            .ok_or_else(|| RuntimeError::Execution("transaction block has no state root".into()))?;
        let transactions = block_store
            .get_block_transactions(&block_hash)
            .map_err(|error| RuntimeError::Execution(error.to_string()))?
            .ok_or_else(|| {
                RuntimeError::Execution("transaction block has no transactions".into())
            })?;
        let (execution_status, table_head) = match transactions
            .find_confirmed_transaction_for_unconfirmed_transaction_id(&transaction_id)
        {
            Some(confirmed) if confirmed.is_accepted() => {
                if !confirmed.transaction().is_execute() {
                    return Err(RuntimeError::Execution(
                        "submitted Varuna transaction finalized as a non-execution".into(),
                    ));
                }
                let key = Plaintext::from(Literal::Field(field_from_digest::<N>(table_id)?));
                let value = self
                    .vm
                    .finalize_store()
                    .get_historical_mapping_value(
                        self.state_program,
                        self.table_head_mapping,
                        key.clone(),
                        block_height,
                    )
                    .map_err(|error| RuntimeError::Execution(error.to_string()))?
                    .ok_or_else(|| {
                        RuntimeError::Execution(
                            "accepted transaction has no same-height table_head".into(),
                        )
                    })?;
                require_exact_table_head_write::<N>(
                    confirmed.finalize_operations(),
                    self.state_program,
                    self.table_head_mapping,
                    &key,
                    value.as_ref(),
                )?;
                (
                    AleoExecutionStatus::Accepted,
                    Some(decode_table_head(value.as_ref(), table_id)?),
                )
            }
            Some(_) => (AleoExecutionStatus::Rejected, None),
            None => {
                let aborted = block_store
                    .get_block_aborted_transaction_ids(&block_hash)
                    .map_err(|error| RuntimeError::Execution(error.to_string()))?
                    .is_some_and(|ids| ids.contains(&transaction_id));
                if !aborted {
                    return Err(RuntimeError::Execution(
                        "transaction index points to a block without a confirmed or aborted entry"
                            .into(),
                    ));
                }
                (AleoExecutionStatus::Aborted, None)
            }
        };
        let final_hash = block_store
            .get_block_hash(block_height)
            .map_err(|error| RuntimeError::Execution(error.to_string()))?
            .ok_or_else(|| {
                RuntimeError::Execution("canonical block disappeared during observation".into())
            })?;
        let final_state_root = block_store
            .get_state_root(block_height)
            .map_err(|error| RuntimeError::Execution(error.to_string()))?
            .ok_or_else(|| {
                RuntimeError::Execution("state root disappeared during observation".into())
            })?;
        if final_hash != block_hash || final_state_root != state_root {
            return Err(RuntimeError::Execution(
                "canonical Aleo block changed during finality observation".into(),
            ));
        }
        let observation = AleoFinalityObservation {
            transaction_id: transaction_id.to_string(),
            block_height,
            block_hash: canonical_digest(&block_hash)?,
            state_root: canonical_digest(&state_root)?,
            confirmation_depth,
            execution_status,
            table_head,
        };
        observation
            .validate()
            .map_err(|error| RuntimeError::Execution(error.to_string()))?;
        Ok(Some(observation))
    }
}

impl<N, C, B> AleoRpc for LocalLedgerAleoRpc<'_, N, C, B>
where
    N: Network,
    C: ConsensusStorage<N>,
    B: ExactTransactionBroadcaster,
{
    fn broadcast_exact(&mut self, transaction: &[u8]) -> std::result::Result<(), String> {
        self.broadcaster.broadcast_exact(transaction)
    }

    fn finalized_observation(
        &mut self,
        transaction_id: &str,
        table_id: Digest,
    ) -> std::result::Result<Option<AleoFinalityObservation>, String> {
        self.observe(transaction_id, table_id)
            .map_err(|error| error.to_string())
    }
}

/// Fee inputs are deliberately explicit. A private record is consumed from
/// this adapter on the first execution attempt; callers must reconcile or
/// replace it before retrying with a different transaction.
#[derive(Debug, Clone)]
pub struct FeePolicy<N: Network> {
    pub private_record: Option<Record<N, Plaintext<N>>>,
    pub priority_fee_in_microcredits: u64,
}

impl<N: Network> Default for FeePolicy<N> {
    fn default() -> Self {
        Self {
            private_record: None,
            priority_fee_in_microcredits: 0,
        }
    }
}

pub struct SnarkVmExecutionSigner<'a, N, C, R>
where
    N: Network,
    C: ConsensusStorage<N>,
    R: Rng + CryptoRng,
{
    vm: &'a VM<N, C>,
    private_key: &'a PrivateKey<N>,
    fee: FeePolicy<N>,
    rng: &'a mut R,
    marker: PhantomData<N>,
}

impl<'a, N, C, R> SnarkVmExecutionSigner<'a, N, C, R>
where
    N: Network,
    C: ConsensusStorage<N>,
    R: Rng + CryptoRng,
{
    pub fn new(
        vm: &'a VM<N, C>,
        private_key: &'a PrivateKey<N>,
        fee: FeePolicy<N>,
        rng: &'a mut R,
    ) -> Self {
        Self {
            vm,
            private_key,
            fee,
            rng,
            marker: PhantomData,
        }
    }

    pub fn values(request: &AleoExecutionRequest) -> Result<Vec<Value<N>>> {
        request.arguments.iter().map(argument_value::<N>).collect()
    }
}

impl<N, C, R> AleoExecutionSigner for SnarkVmExecutionSigner<'_, N, C, R>
where
    N: Network,
    C: ConsensusStorage<N>,
    R: Rng + CryptoRng,
{
    fn sign_exact(
        &mut self,
        request: &AleoExecutionRequest,
    ) -> std::result::Result<SignedTransaction, String> {
        let inputs = Self::values(request).map_err(|error| error.to_string())?;
        let fee_record = self.fee.private_record.take();
        let transaction = self
            .vm
            .execute(
                self.private_key,
                (request.program.as_str(), request.function.as_str()),
                inputs.into_iter(),
                fee_record,
                self.fee.priority_fee_in_microcredits,
                None,
                self.rng,
            )
            .map_err(|error| RuntimeError::Execution(error.to_string()).to_string())?;
        let transaction_id = transaction.id().to_string();
        let bytes = UtilityToBytes::to_bytes_le(&transaction)
            .map_err(|error| RuntimeError::Encoding(error.to_string()).to_string())?;
        if transaction_id.is_empty() || bytes.is_empty() {
            return Err(
                RuntimeError::Encoding("snarkVM returned an empty transaction".into()).to_string(),
            );
        }
        Ok(SignedTransaction {
            transaction_id,
            bytes,
        })
    }
}

fn argument_value<N: Network>(argument: &AleoExecutionArgument) -> Result<Value<N>> {
    let text = match argument {
        AleoExecutionArgument::FieldArray(fields) => {
            if fields.is_empty() {
                return Err(RuntimeError::InvalidRequest(
                    "field-array argument is empty".into(),
                ));
            }
            let values = fields
                .iter()
                .copied()
                .map(field_from_digest::<N>)
                .collect::<Result<Vec<_>>>()?;
            format!(
                "[{}]",
                values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
        AleoExecutionArgument::Proof(bytes) => {
            if bytes.len() != ALEO_VARUNA_PROOF_BYTES {
                return Err(RuntimeError::InvalidRequest(format!(
                    "proof length is {}, expected {ALEO_VARUNA_PROOF_BYTES}",
                    bytes.len()
                )));
            }
            format!(
                "[{}]",
                bytes
                    .iter()
                    .map(|byte| format!("{byte}u8"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
        AleoExecutionArgument::Address(address) => Address::<N>::from_str(address)
            .map_err(|error| RuntimeError::InvalidRequest(error.to_string()))?
            .to_string(),
        AleoExecutionArgument::Signature(signature) => {
            snarkvm_console::account::Signature::<N>::from_str(signature)
                .map_err(|error| RuntimeError::InvalidRequest(error.to_string()))?
                .to_string()
        }
    };
    Value::<N>::from_str(&text).map_err(|error| RuntimeError::InvalidRequest(error.to_string()))
}

fn field_from_digest<N: Network>(digest: [u8; 32]) -> Result<Field<N>> {
    Field::<N>::from_bytes_le(&digest)
        .map_err(|error| RuntimeError::InvalidRequest(format!("invalid field digest: {error}")))
}

fn field_digest<N: Network>(field: Field<N>) -> Result<[u8; 32]> {
    let bytes = field
        .to_bytes_le()
        .map_err(|error| RuntimeError::Encoding(error.to_string()))?;
    bytes
        .try_into()
        .map_err(|_| RuntimeError::Encoding("Aleo field encoding is not 32 bytes".into()))
}

fn canonical_digest<T: UtilityToBytes>(value: &T) -> Result<Digest> {
    let bytes = UtilityToBytes::to_bytes_le(value)
        .map_err(|error| RuntimeError::Encoding(error.to_string()))?;
    bytes.try_into().map_err(|bytes: Vec<u8>| {
        RuntimeError::Encoding(format!(
            "canonical Aleo identifier encoding is {} bytes, expected 32",
            bytes.len()
        ))
    })
}

fn require_exact_table_head_write<N: Network>(
    operations: &[FinalizeOperation<N>],
    program_id: ProgramID<N>,
    mapping_name: Identifier<N>,
    key: &Plaintext<N>,
    value: &Value<N>,
) -> Result<()> {
    let (mapping_id, key_id, value_id) =
        table_head_operation_ids::<N>(program_id, mapping_name, key, value)?;
    let matching_writes = operations
        .iter()
        .filter(|operation| {
            matches!(
                operation,
                FinalizeOperation::InsertKeyValue(m, k, v)
                    | FinalizeOperation::UpdateKeyValue(m, k, v)
                    if *m == mapping_id && *k == key_id && *v == value_id
            )
        })
        .count();
    if matching_writes != 1 {
        return Err(RuntimeError::Execution(format!(
            "accepted transaction contains {matching_writes} exact table_head writes, expected one"
        )));
    }
    let conflicting_writes = operations
        .iter()
        .filter(|operation| {
            matches!(
                operation,
                FinalizeOperation::InsertKeyValue(m, k, _)
                    | FinalizeOperation::UpdateKeyValue(m, k, _)
                    | FinalizeOperation::RemoveKeyValue(m, k)
                    if *m == mapping_id && *k == key_id
            )
        })
        .count();
    if conflicting_writes != 1 {
        return Err(RuntimeError::Execution(format!(
            "accepted transaction contains {conflicting_writes} writes for table_head key, expected one"
        )));
    }
    Ok(())
}

fn table_head_operation_ids<N: Network>(
    program_id: ProgramID<N>,
    mapping_name: Identifier<N>,
    key: &Plaintext<N>,
    value: &Value<N>,
) -> Result<(Field<N>, Field<N>, Field<N>)> {
    let mut mapping_preimage = Vec::new();
    program_id.write_bits_le(&mut mapping_preimage);
    false.write_bits_le(&mut mapping_preimage);
    mapping_name.write_bits_le(&mut mapping_preimage);
    let mapping_id = N::hash_bhp1024(&mapping_preimage)
        .map_err(|error| RuntimeError::Execution(error.to_string()))?;

    let mut key_preimage = mapping_preimage;
    false.write_bits_le(&mut key_preimage);
    key.write_bits_le(&mut key_preimage);
    let key_id = N::hash_bhp1024(&key_preimage)
        .map_err(|error| RuntimeError::Execution(error.to_string()))?;
    let value_hash = N::hash_bhp1024(&value.to_bits_le())
        .map_err(|error| RuntimeError::Execution(error.to_string()))?;
    let value_id = N::hash_bhp1024(&(key_id, value_hash).to_bits_le())
        .map_err(|error| RuntimeError::Execution(error.to_string()))?;
    Ok((mapping_id, key_id, value_id))
}

fn decode_table_head<N: Network>(value: &Value<N>, table_id: Digest) -> Result<AleoTableHead> {
    let Value::Plaintext(Plaintext::Struct(members, _)) = value else {
        return Err(RuntimeError::Execution(
            "table_head mapping value is not a plaintext struct".into(),
        ));
    };
    if members.len() != 14 {
        return Err(RuntimeError::Execution(format!(
            "table_head has {} members, expected 14",
            members.len()
        )));
    }
    let field = |name: &str| -> Result<Digest> {
        match struct_member(members, name)? {
            Plaintext::Literal(Literal::Field(value), _) => field_digest(*value),
            _ => Err(RuntimeError::Execution(format!(
                "table_head member '{name}' is not a field"
            ))),
        }
    };
    let u8_value = |name: &str| -> Result<u8> {
        match struct_member(members, name)? {
            Plaintext::Literal(Literal::U8(value), _) => Ok(**value),
            _ => Err(RuntimeError::Execution(format!(
                "table_head member '{name}' is not a u8"
            ))),
        }
    };
    let u16_value = |name: &str| -> Result<u16> {
        match struct_member(members, name)? {
            Plaintext::Literal(Literal::U16(value), _) => Ok(**value),
            _ => Err(RuntimeError::Execution(format!(
                "table_head member '{name}' is not a u16"
            ))),
        }
    };
    let u32_value = |name: &str| -> Result<u32> {
        match struct_member(members, name)? {
            Plaintext::Literal(Literal::U32(value), _) => Ok(**value),
            _ => Err(RuntimeError::Execution(format!(
                "table_head member '{name}' is not a u32"
            ))),
        }
    };
    let head = AleoTableHead {
        logical: LogicalHead {
            table_id,
            hand_id: u32_value("hand_id")?,
            call_seq: u32_value("last_seq")?,
            state_root: field("state_root")?,
            lifecycle_root: field("lifecycle_root")?,
            overlay_root: field("overlay_root")?,
            transition_commitment: field("last_transition_commitment")?,
        },
        rules_commitment: field("rules_commitment")?,
        fee_config_hash: field("fee_config_hash")?,
        overlay_status: u8_value("overlay_status")?,
        overlay_action: u16_value("overlay_action")?,
        overlay_opening_root: field("overlay_opening_root")?,
        deadline_height: u32_value("deadline_height")?,
        last_circuit_id: field("last_circuit_id")?,
        last_manifest_digest: field("last_manifest_digest")?,
    };
    head.validate()
        .map_err(|error| RuntimeError::Execution(error.to_string()))?;
    Ok(head)
}

fn struct_member<'a, N: Network>(
    members: &'a indexmap::IndexMap<Identifier<N>, Plaintext<N>>,
    name: &str,
) -> Result<&'a Plaintext<N>> {
    let identifier =
        Identifier::from_str(name).map_err(|error| RuntimeError::Execution(error.to_string()))?;
    members
        .get(&identifier)
        .ok_or_else(|| RuntimeError::Execution(format!("table_head is missing member '{name}'")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snarkvm_console::network::MainnetV0;
    use snarkvm_utilities::TestRng;

    fn d(value: u8) -> [u8; 32] {
        [value; 32]
    }

    fn f(value: u8) -> [u8; 32] {
        field_digest(Field::<MainnetV0>::from_u8(value)).unwrap()
    }

    fn statement() -> LeoPublicStatement {
        let mut fields = vec![[0u8; 32]; 22];
        fields[0][0] = 1;
        fields[1][0] = 1;
        fields[2] = f(2);
        fields[3] = f(3);
        fields[20] = f(20);
        fields[21] = f(21);
        LeoPublicStatement { fields }
    }

    #[test]
    fn actor_authorization_signs_the_exact_leo_array_encoding() {
        let rng = &mut TestRng::default();
        let private_key = PrivateKey::<MainnetV0>::new(rng).unwrap();
        let mut actor_statement = statement();
        let (_, address_field) = actor_address_binding(&private_key).unwrap();
        actor_statement.fields[15] = address_field;
        let authorization =
            sign_bound_actor_authorization(&private_key, &actor_statement, 15, rng).unwrap();
        verify_actor_authorization::<MainnetV0>(&authorization, &actor_statement).unwrap();

        let mut changed_amount = actor_statement.clone();
        changed_amount.fields[16] = f(16);
        assert!(verify_actor_authorization::<MainnetV0>(&authorization, &changed_amount).is_err());

        let mut changed_transition = actor_statement.clone();
        changed_transition.fields[20] = f(44);
        assert!(
            verify_actor_authorization::<MainnetV0>(&authorization, &changed_transition).is_err()
        );

        let mut changed_nullifier = actor_statement.clone();
        changed_nullifier.fields[21] = f(45);
        assert!(
            verify_actor_authorization::<MainnetV0>(&authorization, &changed_nullifier).is_err()
        );

        let mut changed_circuit = actor_statement.clone();
        changed_circuit.fields[2] = f(46);
        assert!(verify_actor_authorization::<MainnetV0>(&authorization, &changed_circuit).is_err());

        let mut changed_manifest = actor_statement.clone();
        changed_manifest.fields[3] = f(47);
        assert!(
            verify_actor_authorization::<MainnetV0>(&authorization, &changed_manifest).is_err()
        );

        let other_key = PrivateKey::<MainnetV0>::new(rng).unwrap();
        let other_address = Address::try_from(&other_key).unwrap();
        let mut wrong_actor = authorization.clone();
        wrong_actor.address = other_address.to_string();
        wrong_actor.address_field = field_digest(other_address.to_field().unwrap()).unwrap();
        assert!(verify_actor_authorization::<MainnetV0>(&wrong_actor, &actor_statement).is_err());

        let unbound = statement();
        assert!(sign_bound_actor_authorization(&private_key, &unbound, 15, rng).is_err());
    }

    #[test]
    fn exact_arguments_convert_to_snarkvm_values_without_vm_execution() {
        let request = AleoExecutionRequest {
            relation: aleo_coordinator::RelationKind::CheckContinue,
            program: "zgame_poker_betting_v1.aleo".into(),
            function: "apply_check_continue_v1".into(),
            arguments: vec![
                AleoExecutionArgument::FieldArray(vec![
                    {
                        let mut one = [0u8; 32];
                        one[0] = 1;
                        one
                    },
                    f(2),
                ]),
                AleoExecutionArgument::Proof(vec![7; ALEO_VARUNA_PROOF_BYTES]),
                AleoExecutionArgument::Signature(
                    sign_actor_authorization(
                        &PrivateKey::<MainnetV0>::new(&mut TestRng::default()).unwrap(),
                        &statement(),
                        &mut TestRng::default(),
                    )
                    .unwrap()
                    .signature,
                ),
                AleoExecutionArgument::Address(
                    "aleo1d5hg2z3ma00382pngntdp68e74zv54jdxy249qhaujhks9c72yrs33ddah".into(),
                ),
            ],
            deployment_artifact_digest: d(9),
        };
        let values = SnarkVmExecutionSigner::<
            MainnetV0,
            snarkvm_ledger_store::helpers::memory::ConsensusMemory<MainnetV0>,
            snarkvm_utilities::TestRng,
        >::values(&request)
        .unwrap();
        assert_eq!(values.len(), 4);
        assert!(values[0].to_string().starts_with('['));
        assert!(values[1].to_string().contains("7u8"));
        assert!(values[2].to_string().starts_with("sign1"));
        assert!(values[3].to_string().starts_with("aleo1"));
    }

    #[test]
    fn malformed_proof_length_is_rejected_before_vm_execution() {
        assert!(argument_value::<MainnetV0>(&AleoExecutionArgument::Proof(vec![1; 956])).is_err());
    }

    fn table_head_value() -> Value<MainnetV0> {
        Value::from_str(
            "{ state_root: 2field, lifecycle_root: 3field, rules_commitment: 4field, fee_config_hash: 5field, hand_id: 7u32, last_seq: 21u32, overlay_status: 0u8, overlay_action: 0u16, overlay_opening_root: 0field, overlay_root: 6field, deadline_height: 250u32, last_transition_commitment: 7field, last_circuit_id: 8field, last_manifest_digest: 9field }",
        )
        .unwrap()
    }

    #[test]
    fn table_head_decoder_preserves_exact_leo_layout() {
        let mut table_id = [0u8; 32];
        table_id[0] = 1;
        let head = decode_table_head(&table_head_value(), table_id).unwrap();
        assert_eq!(head.logical.table_id, table_id);
        assert_eq!(head.logical.hand_id, 7);
        assert_eq!(head.logical.call_seq, 21);
        assert_eq!(head.deadline_height, 250);
        assert_eq!(head.overlay_status, 0);
    }

    #[test]
    fn exact_finalize_operation_is_bound_to_plaintext_value() {
        let program = ProgramID::<MainnetV0>::from_str(ALEO_STATE_PROGRAM).unwrap();
        let mapping = Identifier::<MainnetV0>::from_str(ALEO_TABLE_HEAD_MAPPING).unwrap();
        let key = Plaintext::from(Literal::Field(Field::from_u8(1)));
        let value = table_head_value();
        let (mapping_id, key_id, value_id) =
            table_head_operation_ids(program, mapping, &key, &value).unwrap();
        let exact = [FinalizeOperation::UpdateKeyValue(
            mapping_id, key_id, value_id,
        )];
        assert!(require_exact_table_head_write(&exact, program, mapping, &key, &value).is_ok());

        let wrong = [FinalizeOperation::UpdateKeyValue(
            mapping_id,
            key_id,
            Field::from_u8(42),
        )];
        assert!(require_exact_table_head_write(&wrong, program, mapping, &key, &value).is_err());
        let duplicate = [exact[0], exact[0]];
        assert!(
            require_exact_table_head_write(&duplicate, program, mapping, &key, &value).is_err()
        );
    }
}
