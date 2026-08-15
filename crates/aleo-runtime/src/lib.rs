//! Concrete snarkVM 4.7.3 execution adapter.
//!
//! This crate never constructs a VM, opens ledger storage, generates a key, or
//! chooses an RPC endpoint. Production code must inject a VM synchronized to
//! the target Aleo network, a fee policy, and the executor account key. Player
//! authority is a separate one-shot signature over the exact Leo statement.
//! `VM::execute` performs an Aleo execution proof and
//! can therefore be expensive; ordinary coordinator tests do not call it.

use std::{
    fs,
    marker::PhantomData,
    path::PathBuf,
    process::Command,
    str::FromStr,
    sync::atomic::{AtomicU64, Ordering},
};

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
    prelude::{CryptoRng, FromBytes, Rng, SizeInDataBits, ToBytes, ToField},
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
    #[error("Aleo RPC failed: {0}")]
    Rpc(String),
    #[error("Leo CLI failed: {0}")]
    LeoCli(String),
}

pub type Result<T> = std::result::Result<T, RuntimeError>;

pub const ALEO_STATE_PROGRAM: &str = "zgame_poker_state_v1.aleo";
pub const ALEO_TABLE_HEAD_MAPPING: &str = "table_head";
static LEO_INVOCATION_NONCE: AtomicU64 = AtomicU64::new(0);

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

/// Return the exact byte message accepted by Leo/Shield `signMessage` and by
/// the betting wrapper's padded `sign.verify` field array.
///
/// snarkVM byte signatures pack the message into field-capacity chunks. The
/// raw Leo array is padded only when its encoded field stream is not byte
/// aligned, preventing `sign_bytes` from introducing a trailing zero field.
pub fn actor_authorization_message<N: Network>(statement: &LeoPublicStatement) -> Result<Vec<u8>> {
    let fields = padded_statement_fields::<N>(statement)?;
    let bits_per_field = Field::<N>::size_in_data_bits();
    let mut bits = Vec::with_capacity(fields.len() * bits_per_field);
    for field in fields {
        let field_bits = field.to_bits_le();
        if field_bits.len() < bits_per_field {
            return Err(RuntimeError::Encoding(
                "Aleo field bit encoding is shorter than its data capacity".into(),
            ));
        }
        bits.extend(field_bits.into_iter().take(bits_per_field));
    }
    if bits.len() % 8 != 0 {
        return Err(RuntimeError::Encoding(
            "padded actor authorization message is not byte aligned".into(),
        ));
    }
    Ok(bits
        .chunks_exact(8)
        .map(|chunk| {
            chunk
                .iter()
                .enumerate()
                .fold(0u8, |byte, (index, bit)| byte | (u8::from(*bit) << index))
        })
        .collect())
}

/// Sign the exact padded message consumed by `sign.verify` in the betting
/// wrapper. This is the same byte API exposed by browser Aleo wallets.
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
    let message = actor_authorization_message::<N>(statement)?;
    let signature = private_key
        .sign_bytes(&message, rng)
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
    let message = actor_authorization_message::<N>(statement)?;
    if !signature.verify_bytes(&address, &message) {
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

fn padded_statement_fields<N: Network>(statement: &LeoPublicStatement) -> Result<Vec<Field<N>>> {
    let mut padded = statement.clone();
    for added_fields in 0..=8 {
        let message_fields = statement_message::<N>(&padded)?;
        if (message_fields.len() * Field::<N>::size_in_data_bits()) % 8 == 0 {
            return Ok(message_fields);
        }
        if added_fields < 8 {
            padded.fields.push([0; 32]);
        }
    }
    Err(RuntimeError::Encoding(
        "actor authorization array did not become byte aligned after eight raw padding fields"
            .into(),
    ))
}

/// Network transport stays outside the ledger observer. Implementations may
/// use an authenticated node RPC, a validator mempool, or a local snarkOS
/// endpoint, but retries must submit the exact persisted transaction bytes.
pub trait ExactTransactionBroadcaster {
    fn broadcast_exact(&mut self, transaction: &[u8]) -> std::result::Result<(), String>;
}

/// Converts an authenticated coordinator request into wallet/CLI literals.
/// Keeping this conversion beside the snarkVM signer prevents the HTTP layer
/// from reimplementing field, proof, address, or signature formatting.
pub fn aleo_execution_inputs<N: Network>(request: &AleoExecutionRequest) -> Result<Vec<String>> {
    request
        .arguments
        .iter()
        .map(|argument| argument_value::<N>(argument).map(|value| value.to_string()))
        .collect()
}

/// Exact transaction signer backed by the official Leo CLI. This is a
/// deployment adapter for hosts that do not embed a synchronized snarkVM VM.
/// It deliberately omits `--broadcast`: the resulting JSON transaction is
/// first persisted by the coordinator outbox and only then sent by
/// [`ExplorerBroadcaster`], preserving exact retry bytes.
pub struct LeoCliExecutionSigner<N: Network> {
    leo_bin: PathBuf,
    private_key: String,
    network: String,
    endpoint: String,
    priority_fee_microcredits: u64,
    marker: PhantomData<N>,
}

impl<N: Network> LeoCliExecutionSigner<N> {
    pub fn new(
        leo_bin: impl Into<PathBuf>,
        private_key: impl Into<String>,
        network: impl Into<String>,
        endpoint: impl Into<String>,
        priority_fee_microcredits: u64,
    ) -> Result<Self> {
        let private_key = private_key.into();
        PrivateKey::<N>::from_str(private_key.trim())
            .map_err(|error| RuntimeError::InvalidRequest(error.to_string()))?;
        let network = network.into();
        if network != "testnet" && network != "mainnet" && network != "canary" {
            return Err(RuntimeError::InvalidRequest(format!(
                "unsupported Leo network {network}"
            )));
        }
        let endpoint = endpoint.into().trim_end_matches('/').to_owned();
        if endpoint.is_empty() {
            return Err(RuntimeError::InvalidRequest(
                "Leo RPC endpoint is empty".into(),
            ));
        }
        Ok(Self {
            leo_bin: leo_bin.into(),
            private_key,
            network,
            endpoint,
            priority_fee_microcredits,
            marker: PhantomData,
        })
    }

    /// Signs one explicit Leo program call without broadcasting it.
    ///
    /// This is used for permissionless protocol-maintenance calls such as
    /// table genesis. The caller owns the exact, already validated literals;
    /// the signer never accepts a shell command or interpolates an argument.
    pub fn sign_literal_execution(
        &self,
        program: &str,
        function: &str,
        inputs: &[String],
    ) -> Result<SignedTransaction> {
        self.invoke_literals(program, function, inputs)
    }

    fn invoke(&self, request: &AleoExecutionRequest) -> Result<SignedTransaction> {
        let inputs = aleo_execution_inputs::<N>(request)?;
        self.invoke_literals(&request.program, &request.function, &inputs)
    }

    fn invoke_literals(
        &self,
        program: &str,
        function: &str,
        inputs: &[String],
    ) -> Result<SignedTransaction> {
        let nonce = LEO_INVOCATION_NONCE.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("zgame-aleo-leo-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).map_err(|error| {
            RuntimeError::LeoCli(format!("create {}: {error}", directory.display()))
        })?;
        // Leo 4.4.1's `--json-output` contains a command report (including a
        // preview transaction ID) rather than the signed transaction. `--save`
        // writes the exact broadcastable execution JSON instead.
        let output_path = directory.join("transaction.execution.json");
        let mut command = Command::new(&self.leo_bin);
        command
            .arg("execute")
            .arg(format!("{program}::{function}"))
            .args(inputs)
            .arg("--yes")
            .arg("--network")
            .arg(&self.network)
            .arg("--endpoint")
            .arg(&self.endpoint)
            .arg("--no-local")
            .arg("--save")
            .arg(&directory)
            .arg("--priority-fees")
            .arg(self.priority_fee_microcredits.to_string())
            .env("PRIVATE_KEY", self.private_key.trim());
        let output = command.output().map_err(|error| {
            RuntimeError::LeoCli(format!("start {}: {error}", self.leo_bin.display()))
        });
        let result = match output {
            Ok(output) if output.status.success() => {
                let bytes = fs::read(&output_path).map_err(|error| {
                    RuntimeError::LeoCli(format!(
                        "read Leo JSON output {}: {error}",
                        output_path.display()
                    ))
                })?;
                signed_transaction_from_leo_json(&bytes)
            }
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let stdout = String::from_utf8_lossy(&output.stdout);
                Err(RuntimeError::LeoCli(format!(
                    "execution exited with {}: {}{}",
                    output.status,
                    truncate_cli_output(&stderr),
                    truncate_cli_output(&stdout)
                )))
            }
            Err(error) => Err(error),
        };
        let _ = fs::remove_dir_all(&directory);
        result
    }
}

impl<N: Network> AleoExecutionSigner for LeoCliExecutionSigner<N> {
    fn sign_exact(
        &mut self,
        request: &AleoExecutionRequest,
    ) -> std::result::Result<SignedTransaction, String> {
        self.invoke(request).map_err(|error| error.to_string())
    }
}

fn truncate_cli_output(value: &str) -> String {
    const LIMIT: usize = 2_000;
    let value = value.trim();
    if value.chars().count() <= LIMIT {
        value.to_owned()
    } else {
        format!("{}…", value.chars().take(LIMIT).collect::<String>())
    }
}

fn signed_transaction_from_leo_json(bytes: &[u8]) -> Result<SignedTransaction> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|error| RuntimeError::LeoCli(format!("decode Leo JSON output: {error}")))?;
    let transaction = find_execute_transaction_json(&value).ok_or_else(|| {
        RuntimeError::LeoCli("Leo JSON output contains no execute transaction".into())
    })?;
    let transaction_id = transaction
        .get("id")
        .and_then(serde_json::Value::as_str)
        .filter(|value| value.starts_with("at1"))
        .ok_or_else(|| RuntimeError::LeoCli("Leo transaction has no canonical ID".into()))?
        .to_owned();
    let bytes = serde_json::to_vec(&transaction)
        .map_err(|error| RuntimeError::LeoCli(format!("encode Leo transaction: {error}")))?;
    Ok(SignedTransaction {
        transaction_id,
        bytes,
    })
}

fn find_execute_transaction_json(value: &serde_json::Value) -> Option<serde_json::Value> {
    match value {
        serde_json::Value::Object(object)
            if object.get("type").and_then(serde_json::Value::as_str) == Some("execute")
                && object
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|id| id.starts_with("at1"))
                && object.contains_key("execution") =>
        {
            Some(value.clone())
        }
        serde_json::Value::Object(object) => {
            object.values().find_map(find_execute_transaction_json)
        }
        serde_json::Value::Array(values) => values.iter().find_map(find_execute_transaction_json),
        serde_json::Value::String(text) => serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|nested| find_execute_transaction_json(&nested)),
        _ => None,
    }
}

#[derive(Clone)]
pub struct ExplorerBroadcaster {
    client: reqwest::blocking::Client,
    network_url: String,
}

impl ExplorerBroadcaster {
    pub fn new(endpoint: &str, network: &str) -> Result<Self> {
        let endpoint = endpoint.trim_end_matches('/');
        if endpoint.is_empty() || network.is_empty() {
            return Err(RuntimeError::InvalidRequest(
                "Explorer endpoint or network is empty".into(),
            ));
        }
        Ok(Self {
            client: reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .map_err(|error| RuntimeError::Rpc(error.to_string()))?,
            network_url: format!("{endpoint}/{network}"),
        })
    }

    fn url(&self, suffix: &str) -> String {
        format!("{}/{}", self.network_url, suffix.trim_start_matches('/'))
    }
}

impl ExactTransactionBroadcaster for ExplorerBroadcaster {
    fn broadcast_exact(&mut self, transaction: &[u8]) -> std::result::Result<(), String> {
        let value: serde_json::Value = serde_json::from_slice(transaction)
            .map_err(|error| format!("persisted transaction is not JSON: {error}"))?;
        let expected_id = value
            .get("id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "persisted transaction JSON has no ID".to_owned())?;
        let response = self
            .client
            .post(self.url("transaction/broadcast"))
            .json(&value)
            .send()
            .map_err(|error| format!("Aleo broadcast RPC is unavailable: {error}"))?;
        let status = response.status();
        let body = response
            .text()
            .map_err(|error| format!("read Aleo broadcast response: {error}"))?;
        if !status.is_success() {
            let known = self
                .client
                .get(self.url(&format!("transaction/{expected_id}")))
                .send()
                .ok()
                .filter(|response| response.status().is_success())
                .and_then(|response| response.json::<serde_json::Value>().ok())
                .and_then(|value| {
                    value
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                })
                .is_some_and(|transaction_id| transaction_id == expected_id);
            if known {
                return Ok(());
            }
            return Err(format!("Aleo broadcast failed ({status}): {body}"));
        }
        let reported = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|value| find_at1_string(&value).map(str::to_owned))
            .unwrap_or_else(|| body.trim_matches('"').trim().to_owned());
        if reported != expected_id {
            return Err(format!(
                "Aleo broadcast returned transaction {reported}, expected {expected_id}"
            ));
        }
        Ok(())
    }
}

fn find_at1_string(value: &serde_json::Value) -> Option<&str> {
    match value {
        serde_json::Value::String(value) if value.starts_with("at1") => Some(value),
        serde_json::Value::Array(values) => values.iter().find_map(find_at1_string),
        serde_json::Value::Object(values) => values.values().find_map(find_at1_string),
        _ => None,
    }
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
        _expected_request: &AleoExecutionRequest,
    ) -> std::result::Result<Option<AleoFinalityObservation>, String> {
        self.observe(transaction_id, table_id)
            .map_err(|error| error.to_string())
    }
}

/// Testnet/Mainnet observer backed by the public Aleo REST surface. It
/// authenticates inclusion through the canonical block returned for the
/// transaction ID, enforces confirmation depth, rechecks that height's block
/// hash and state root, and only then reads `table_head`. Per-table submission
/// remains serial, so a newer value for the same key is treated as a mismatch
/// by coordinator reconciliation instead of being accepted as the submitted
/// transition.
pub struct ExplorerAleoRpc<N: Network> {
    broadcaster: ExplorerBroadcaster,
    /// An optional independently operated node used only when the primary
    /// Explorer index is behind consensus. Broadcasts always use `broadcaster`.
    inclusion_observer: Option<ExplorerBroadcaster>,
    minimum_confirmations: u32,
    marker: PhantomData<N>,
}

impl<N: Network> ExplorerAleoRpc<N> {
    pub fn new(endpoint: &str, network: &str, minimum_confirmations: u32) -> Result<Self> {
        Self::new_with_inclusion_observer(endpoint, None, network, minimum_confirmations)
    }

    pub fn new_with_inclusion_observer(
        endpoint: &str,
        inclusion_observer_endpoint: Option<&str>,
        network: &str,
        minimum_confirmations: u32,
    ) -> Result<Self> {
        if minimum_confirmations == 0 {
            return Err(RuntimeError::InvalidRequest(
                "minimum Aleo confirmation depth must be nonzero".into(),
            ));
        }
        Ok(Self {
            broadcaster: ExplorerBroadcaster::new(endpoint, network)?,
            inclusion_observer: inclusion_observer_endpoint
                .filter(|value| !value.trim().is_empty())
                .map(|endpoint| ExplorerBroadcaster::new(endpoint, network))
                .transpose()?,
            minimum_confirmations,
            marker: PhantomData,
        })
    }

    fn get_text_from(
        &self,
        broadcaster: &ExplorerBroadcaster,
        suffix: &str,
    ) -> Result<Option<String>> {
        let response = broadcaster
            .client
            .get(broadcaster.url(suffix))
            .send()
            .map_err(|error| RuntimeError::Rpc(error.to_string()))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let status = response.status();
        let body = response
            .text()
            .map_err(|error| RuntimeError::Rpc(error.to_string()))?;
        if !status.is_success() {
            return Err(RuntimeError::Rpc(format!(
                "GET {suffix} failed ({status}): {body}"
            )));
        }
        Ok(Some(body))
    }

    fn get_text(&self, suffix: &str) -> Result<Option<String>> {
        self.get_text_from(&self.broadcaster, suffix)
    }

    fn get_json_from(
        &self,
        broadcaster: &ExplorerBroadcaster,
        suffix: &str,
    ) -> Result<Option<serde_json::Value>> {
        let Some(body) = self.get_text_from(broadcaster, suffix)? else {
            return Ok(None);
        };
        serde_json::from_str(&body)
            .map(Some)
            .map_err(|error| RuntimeError::Rpc(format!("decode GET {suffix}: {error}")))
    }

    fn observe(
        &self,
        transaction_id: &str,
        table_id: Digest,
        expected_program: &str,
        expected_function: &str,
    ) -> Result<Option<AleoFinalityObservation>> {
        N::TransactionID::from_str(transaction_id)
            .map_err(|_| RuntimeError::InvalidRequest("invalid Aleo transaction ID".into()))?;
        let primary_block_hash = self
            .get_text(&format!("find/blockHash/{transaction_id}"))?
            .map(|body| rpc_optional_string(&body, "block hash"))
            .transpose()?
            .flatten();
        let (observer, using_inclusion_observer, block_hash_text) = match primary_block_hash {
            Some(value) => (&self.broadcaster, false, value),
            None => match &self.inclusion_observer {
                Some(observer) => {
                    let block_hash = self
                        .get_text_from(observer, &format!("find/blockHash/{transaction_id}"))?
                        .map(|body| rpc_optional_string(&body, "block hash"))
                        .transpose()?
                        .flatten();
                    match block_hash {
                        Some(value) => (observer, true, value),
                        None => return Ok(None),
                    }
                }
                None => return Ok(None),
            },
        };
        let block = self
            .get_json_from(observer, &format!("block/{block_hash_text}"))?
            .ok_or_else(|| RuntimeError::Rpc("transaction block disappeared".into()))?;
        let observed_hash = json_string(&block, &["block_hash"])?;
        if observed_hash != block_hash_text {
            return Err(RuntimeError::Rpc(
                "transaction lookup and block body disagree on block hash".into(),
            ));
        }
        let height = json_u64_path(&block, &["header", "metadata", "height"])?;
        let block_height = u32::try_from(height)
            .map_err(|_| RuntimeError::Rpc("Aleo block height exceeds u32".into()))?;
        let confirmation_depth = if using_inclusion_observer {
            // snarkOS nodes do not expose Explorer's `latest/height` route.
            // A canonical block at H + (depth - 1) proves that the inclusion
            // block has at least the configured number of descendants.
            let required_height = block_height
                .checked_add(self.minimum_confirmations.saturating_sub(1))
                .ok_or_else(|| {
                    RuntimeError::Rpc("Aleo confirmation height overflows u32".into())
                })?;
            if self
                .get_json_from(observer, &format!("block/{required_height}"))?
                .is_none()
            {
                return Ok(None);
            }
            self.minimum_confirmations
        } else {
            let latest_height = self
                .get_text("latest/height")?
                .ok_or_else(|| RuntimeError::Rpc("latest Aleo height is missing".into()))?
                .trim()
                .parse::<u32>()
                .map_err(|error| {
                    RuntimeError::Rpc(format!("invalid latest Aleo height: {error}"))
                })?;
            let depth = latest_height
                .checked_sub(block_height)
                .and_then(|distance| distance.checked_add(1))
                .ok_or_else(|| RuntimeError::Rpc("invalid Aleo confirmation depth".into()))?;
            if depth < self.minimum_confirmations {
                return Ok(None);
            }
            depth
        };

        let canonical = self
            .get_json_from(observer, &format!("block/{block_height}"))?
            .ok_or_else(|| RuntimeError::Rpc("canonical Aleo block is missing".into()))?;
        if json_string(&canonical, &["block_hash"])? != block_hash_text {
            return Err(RuntimeError::Rpc(
                "transaction block is no longer canonical".into(),
            ));
        }
        let state_root_body = self
            .get_text_from(observer, &format!("stateRoot/{block_height}"))?
            .ok_or_else(|| RuntimeError::Rpc("Aleo state root is missing".into()))?;
        let state_root_text = rpc_string(&state_root_body, "state root")?;
        let block_hash = N::BlockHash::from_str(&block_hash_text)
            .map_err(|_| RuntimeError::Rpc("invalid Aleo block hash".into()))?;
        let state_root = N::StateRoot::from_str(&state_root_text)
            .map_err(|_| RuntimeError::Rpc("invalid Aleo state root".into()))?;

        let (execution_status, table_head) = if let Some(confirmed) =
            find_confirmed_transaction_json(&block, transaction_id)
        {
            let status = confirmed
                .get("status")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| RuntimeError::Rpc("confirmed transaction has no status".into()))?;
            match status {
                "accepted" => {
                    validate_execution_target(confirmed, expected_program, expected_function)?;
                    let table_field = field_from_digest::<N>(table_id)?;
                    let mapping = self
                        .get_text_from(observer, &format!(
                            "program/{ALEO_STATE_PROGRAM}/mapping/{ALEO_TABLE_HEAD_MAPPING}/{table_field}"
                        ))?
                        .ok_or_else(|| {
                            RuntimeError::Rpc("accepted transaction has no table_head".into())
                        })?;
                    let literal = rpc_string(&mapping, "table_head")?;
                    let value = Value::<N>::from_str(&literal)
                        .map_err(|error| RuntimeError::Rpc(error.to_string()))?;
                    (
                        AleoExecutionStatus::Accepted,
                        Some(decode_table_head(&value, table_id)?),
                    )
                }
                "rejected" => (AleoExecutionStatus::Rejected, None),
                other => {
                    return Err(RuntimeError::Rpc(format!(
                        "unknown confirmed transaction status {other}"
                    )));
                }
            }
        } else if json_array_contains(&block, "aborted_transaction_ids", transaction_id) {
            (AleoExecutionStatus::Aborted, None)
        } else {
            // snarkOS indexes a rejected execution under the original
            // transmission ID, but stores only its fee transaction in the
            // block. The query by that original ID therefore identifies the
            // canonical block while no entry has that same transaction ID.
            // A fee-only receipt at the exact queried ID is the node's
            // unambiguous rejected-execution representation.
            let receipt = self
                .get_json_from(observer, &format!("transaction/{transaction_id}"))?
                .ok_or_else(|| {
                    RuntimeError::Rpc(
                        "transaction block has neither a confirmed nor aborted entry".into(),
                    )
                })?;
            if rejected_execution_receipt(&receipt)? {
                (AleoExecutionStatus::Rejected, None)
            } else {
                return Err(RuntimeError::Rpc(
                    "transaction lookup does not match a confirmed, aborted, or rejected execution"
                        .into(),
                ));
            }
        };
        let observation = AleoFinalityObservation {
            transaction_id: transaction_id.to_owned(),
            block_height,
            block_hash: canonical_digest(&block_hash)?,
            state_root: canonical_digest(&state_root)?,
            confirmation_depth,
            execution_status,
            table_head,
        };
        observation
            .validate()
            .map_err(|error| RuntimeError::Rpc(error.to_string()))?;
        Ok(Some(observation))
    }

    pub fn observe_program_transition(
        &self,
        transaction_id: &str,
        table_id: Digest,
        program: &str,
        function: &str,
    ) -> Result<Option<AleoFinalityObservation>> {
        self.observe(transaction_id, table_id, program, function)
    }
}

impl<N: Network> AleoRpc for ExplorerAleoRpc<N> {
    fn broadcast_exact(&mut self, transaction: &[u8]) -> std::result::Result<(), String> {
        self.broadcaster.broadcast_exact(transaction)
    }

    fn finalized_observation(
        &mut self,
        transaction_id: &str,
        table_id: Digest,
        expected_request: &AleoExecutionRequest,
    ) -> std::result::Result<Option<AleoFinalityObservation>, String> {
        self.observe(
            transaction_id,
            table_id,
            &expected_request.program,
            &expected_request.function,
        )
        .map_err(|error| error.to_string())
    }
}

fn rpc_string(body: &str, label: &str) -> Result<String> {
    rpc_optional_string(body, label)?.ok_or_else(|| RuntimeError::Rpc(format!("{label} is null")))
}

fn rpc_optional_string(body: &str, label: &str) -> Result<Option<String>> {
    match serde_json::from_str::<serde_json::Value>(body) {
        Ok(serde_json::Value::String(value)) if !value.is_empty() => Ok(Some(value)),
        Ok(serde_json::Value::Null) => Ok(None),
        Ok(_) => Err(RuntimeError::Rpc(format!(
            "{label} response is not a JSON string"
        ))),
        Err(_) if !body.trim().is_empty() => Ok(Some(body.trim().to_owned())),
        Err(error) => Err(RuntimeError::Rpc(format!(
            "decode {label} response: {error}"
        ))),
    }
}

fn json_string(value: &serde_json::Value, path: &[&str]) -> Result<String> {
    let mut current = value;
    for name in path {
        current = current
            .get(*name)
            .ok_or_else(|| RuntimeError::Rpc(format!("JSON is missing {}", path.join("."))))?;
    }
    current
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| RuntimeError::Rpc(format!("JSON {} is not a string", path.join("."))))
}

fn json_u64_path(value: &serde_json::Value, path: &[&str]) -> Result<u64> {
    let mut current = value;
    for name in path {
        current = current
            .get(*name)
            .ok_or_else(|| RuntimeError::Rpc(format!("JSON is missing {}", path.join("."))))?;
    }
    current
        .as_u64()
        .ok_or_else(|| RuntimeError::Rpc(format!("JSON {} is not a u64", path.join("."))))
}

fn rejected_execution_receipt(value: &serde_json::Value) -> Result<bool> {
    Ok(json_string(value, &["type"])? == "fee")
}

fn find_confirmed_transaction_json<'a>(
    block: &'a serde_json::Value,
    transaction_id: &str,
) -> Option<&'a serde_json::Value> {
    block.get("transactions")?.as_array()?.iter().find(|entry| {
        entry
            .get("transaction")
            .and_then(|transaction| transaction.get("id"))
            .and_then(serde_json::Value::as_str)
            == Some(transaction_id)
    })
}

fn validate_execution_target(
    confirmed: &serde_json::Value,
    expected_program: &str,
    expected_function: &str,
) -> Result<()> {
    let transitions = confirmed
        .get("transaction")
        .and_then(|transaction| transaction.get("execution"))
        .and_then(|execution| execution.get("transitions"))
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| RuntimeError::Rpc("accepted transaction has no transitions".into()))?;
    let matches = transitions
        .iter()
        .filter(|transition| {
            transition
                .get("program")
                .and_then(serde_json::Value::as_str)
                == Some(expected_program)
                && transition
                    .get("function")
                    .and_then(serde_json::Value::as_str)
                    == Some(expected_function)
        })
        .count();
    if matches != 1 {
        return Err(RuntimeError::Rpc(format!(
            "accepted transaction contains {matches} matching {}::{} transitions, expected one",
            expected_program, expected_function
        )));
    }
    Ok(())
}

fn json_array_contains(value: &serde_json::Value, name: &str, needle: &str) -> bool {
    match value {
        serde_json::Value::Object(values) => {
            values.get(name).is_some_and(|candidate| {
                candidate
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(needle)))
            }) || values
                .values()
                .any(|value| json_array_contains(value, name, needle))
        }
        serde_json::Value::Array(values) => values
            .iter()
            .any(|value| json_array_contains(value, name, needle)),
        _ => false,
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
        let padded_fields = padded_statement_fields::<MainnetV0>(&actor_statement).unwrap();
        assert_eq!(padded_fields.len(), 26);
        let wallet_message = actor_authorization_message::<MainnetV0>(&actor_statement).unwrap();
        assert_eq!(wallet_message.len(), 819);
        let signature = Signature::<MainnetV0>::from_str(&authorization.signature).unwrap();
        let address = Address::<MainnetV0>::from_str(&authorization.address).unwrap();
        assert!(signature.verify(&address, &padded_fields));

        let mut terminal_statement = actor_statement.clone();
        terminal_statement.fields.resize(29, [0; 32]);
        let terminal_fields = padded_statement_fields::<MainnetV0>(&terminal_statement).unwrap();
        assert_eq!(terminal_fields.len(), 36);
        assert_eq!(
            actor_authorization_message::<MainnetV0>(&terminal_statement)
                .unwrap()
                .len(),
            1_134
        );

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

    #[test]
    fn explorer_block_fixture_binds_one_exact_execution_target() {
        let block = serde_json::json!({
            "transactions": [{
                "status": "accepted",
                "transaction": {
                    "id": "at1fixture",
                    "execution": {
                        "transitions": [
                            {
                                "program": "credits.aleo",
                                "function": "fee_public"
                            },
                            {
                                "program": "zgame_poker_betting_v1.aleo",
                                "function": "apply_check_continue_v1"
                            }
                        ]
                    }
                }
            }],
            "aborted_transaction_ids": ["at1aborted"]
        });
        let confirmed = find_confirmed_transaction_json(&block, "at1fixture").unwrap();
        validate_execution_target(
            confirmed,
            "zgame_poker_betting_v1.aleo",
            "apply_check_continue_v1",
        )
        .unwrap();
        assert!(
            validate_execution_target(
                confirmed,
                "zgame_poker_betting_v1.aleo",
                "apply_call_continue_v1",
            )
            .is_err()
        );
        let mut duplicated = confirmed.clone();
        let transitions = duplicated["transaction"]["execution"]["transitions"]
            .as_array_mut()
            .unwrap();
        transitions.push(transitions[1].clone());
        assert!(
            validate_execution_target(
                &duplicated,
                "zgame_poker_betting_v1.aleo",
                "apply_check_continue_v1",
            )
            .is_err()
        );
        assert!(json_array_contains(
            &block,
            "aborted_transaction_ids",
            "at1aborted"
        ));
    }

    #[test]
    fn snarkos_fee_receipt_represents_a_rejected_execution() {
        assert!(rejected_execution_receipt(&serde_json::json!({ "type": "fee" })).unwrap());
        assert!(!rejected_execution_receipt(&serde_json::json!({ "type": "execute" })).unwrap());
    }

    #[test]
    fn null_block_hash_is_treated_as_an_unindexed_transaction() {
        assert_eq!(rpc_optional_string("null", "block hash").unwrap(), None);
        assert_eq!(
            rpc_optional_string("\"ab1fixture\"", "block hash").unwrap(),
            Some("ab1fixture".into())
        );
    }

    #[test]
    fn leo_json_output_extracts_one_exact_unbroadcast_transaction() {
        let bytes = br#"{
            "command": "execute",
            "result": {
                "transaction": {
                    "type": "execute",
                    "id": "at1exacttransaction",
                    "execution": { "transitions": [] }
                }
            }
        }"#;
        let signed = signed_transaction_from_leo_json(bytes).unwrap();
        assert_eq!(signed.transaction_id, "at1exacttransaction");
        let transaction: serde_json::Value = serde_json::from_slice(&signed.bytes).unwrap();
        assert_eq!(transaction["id"], "at1exacttransaction");
        assert_eq!(transaction["type"], "execute");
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
