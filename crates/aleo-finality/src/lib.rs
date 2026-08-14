//! Aleo-native bounded asynchronous finality.
//!
//! This crate does not know about an execution host, an external chain, a
//! prover implementation, an RPC client, or a repository. It is the durable
//! serializable authority driven by those adapters.

use std::collections::BTreeMap;

use borsh::{BorshDeserialize, BorshSerialize};
use thiserror::Error;

pub type Digest = [u8; 32];

pub const DEFAULT_MAX_UNCONFIRMED_PER_TABLE: u32 = 2;
pub const DEFAULT_MAX_UNCONFIRMED_GLOBAL: u32 = 256;
pub const DEFAULT_MAX_PROVING_ATTEMPTS: u32 = 8;
pub const DEFAULT_PROVING_LEASE_SECONDS: u64 = 300;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FinalityError {
    #[error("invalid finality input: {0}")]
    Invalid(String),
    #[error("unknown table")]
    UnknownTable,
    #[error("unknown proof job")]
    UnknownJob,
    #[error("table is frozen: {0}")]
    Frozen(String),
    #[error("confirmed barrier is not satisfied: {0}")]
    Barrier(String),
}

pub type Result<T> = std::result::Result<T, FinalityError>;

fn nonzero(value: Digest) -> bool {
    value != [0; 32]
}

/// Incremental state identity known before an Aleo transaction finalizes.
///
/// It deliberately excludes `deadline_height`: v16 proofs bind a duration,
/// while the Aleo program derives the absolute deadline from the block height
/// that finalizes the ordered transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct LogicalHead {
    pub table_id: Digest,
    pub hand_id: u32,
    pub call_seq: u32,
    pub state_root: Digest,
    pub lifecycle_root: Digest,
    pub overlay_root: Digest,
    pub transition_commitment: Digest,
}

impl LogicalHead {
    pub fn validate(self) -> Result<()> {
        if !nonzero(self.table_id)
            || !nonzero(self.state_root)
            || !nonzero(self.lifecycle_root)
            || !nonzero(self.overlay_root)
            || !nonzero(self.transition_commitment)
        {
            return Err(FinalityError::Invalid(
                "logical head contains a zero identity or root".into(),
            ));
        }
        Ok(())
    }
}

/// Exact public value stored in the Aleo `table_head` mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct AleoTableHead {
    pub logical: LogicalHead,
    pub rules_commitment: Digest,
    pub fee_config_hash: Digest,
    pub overlay_status: u8,
    pub overlay_action: u16,
    pub overlay_opening_root: Digest,
    pub deadline_height: u32,
    pub last_circuit_id: Digest,
    pub last_manifest_digest: Digest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum AleoExecutionStatus {
    Accepted,
    Rejected,
    Aborted,
}

/// Canonical evidence for one submitted transaction at one Aleo block height.
///
/// The mapping value is present only for an accepted execution. Rejected and
/// aborted transactions are terminal observations too: they must freeze the
/// tentative suffix instead of being polled forever as if they were pending.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct AleoFinalityObservation {
    pub transaction_id: String,
    pub block_height: u32,
    pub block_hash: Digest,
    pub state_root: Digest,
    pub confirmation_depth: u32,
    pub execution_status: AleoExecutionStatus,
    pub table_head: Option<AleoTableHead>,
}

impl AleoFinalityObservation {
    pub fn validate(&self) -> Result<()> {
        if self.transaction_id.is_empty()
            || self.block_height == 0
            || !nonzero(self.block_hash)
            || !nonzero(self.state_root)
            || self.confirmation_depth == 0
        {
            return Err(FinalityError::Invalid(
                "Aleo finality observation has an incomplete canonical block identity".into(),
            ));
        }
        match (self.execution_status, self.table_head) {
            (AleoExecutionStatus::Accepted, Some(head)) => head.validate(),
            (AleoExecutionStatus::Rejected | AleoExecutionStatus::Aborted, None) => Ok(()),
            (AleoExecutionStatus::Accepted, None) => Err(FinalityError::Invalid(
                "accepted Aleo execution has no same-height table_head".into(),
            )),
            (AleoExecutionStatus::Rejected | AleoExecutionStatus::Aborted, Some(_)) => {
                Err(FinalityError::Invalid(
                    "failed Aleo execution unexpectedly carries a post-state table_head".into(),
                ))
            }
        }
    }
}

impl AleoTableHead {
    pub fn validate(self) -> Result<()> {
        self.logical.validate()?;
        if !nonzero(self.rules_commitment)
            || !nonzero(self.fee_config_hash)
            || self.deadline_height == 0
            || !nonzero(self.last_circuit_id)
            || !nonzero(self.last_manifest_digest)
        {
            return Err(FinalityError::Invalid(
                "Aleo table head contains a zero authenticated field".into(),
            ));
        }
        if self.overlay_status > 2 {
            return Err(FinalityError::Invalid(
                "Aleo table head has an unknown overlay status".into(),
            ));
        }
        if self.overlay_status != 0 && !nonzero(self.overlay_opening_root) {
            return Err(FinalityError::Invalid(
                "active Aleo overlay head has a zero opening root".into(),
            ));
        }
        Ok(())
    }
}

/// Proof-bound expectation for a future Aleo mapping value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ExpectedAleoHead {
    pub logical: LogicalHead,
    pub rules_commitment: Digest,
    pub fee_config_hash: Digest,
    pub overlay_status: u8,
    pub overlay_action: u16,
    pub overlay_opening_root: Digest,
    pub timeout_blocks: u32,
    pub circuit_id: Digest,
    pub manifest_digest: Digest,
}

impl ExpectedAleoHead {
    pub fn validate(self) -> Result<()> {
        self.logical.validate()?;
        if !nonzero(self.rules_commitment)
            || !nonzero(self.fee_config_hash)
            || self.timeout_blocks == 0
            || !nonzero(self.circuit_id)
            || !nonzero(self.manifest_digest)
            || self.overlay_status > 2
            || (self.overlay_status != 0 && !nonzero(self.overlay_opening_root))
        {
            return Err(FinalityError::Invalid(
                "expected Aleo table head is not canonical".into(),
            ));
        }
        Ok(())
    }

    pub fn finalized_at(self, block_height: u32) -> Result<AleoTableHead> {
        let deadline_height = block_height
            .checked_add(self.timeout_blocks)
            .ok_or_else(|| FinalityError::Invalid("Aleo deadline height overflow".into()))?;
        let head = AleoTableHead {
            logical: self.logical,
            rules_commitment: self.rules_commitment,
            fee_config_hash: self.fee_config_hash,
            overlay_status: self.overlay_status,
            overlay_action: self.overlay_action,
            overlay_opening_root: self.overlay_opening_root,
            deadline_height,
            last_circuit_id: self.circuit_id,
            last_manifest_digest: self.manifest_digest,
        };
        head.validate()?;
        Ok(head)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum ProofStatus {
    Accepted,
    Proving,
    Proved,
    Prepared,
    Submitted,
    Finalized,
    RetryableFailure,
    PermanentFailure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum HeadProgression {
    SameHand,
    NextHand,
}

impl HeadProgression {
    pub fn validate(self, pre: LogicalHead, post: LogicalHead) -> bool {
        match self {
            Self::SameHand => {
                pre.hand_id == post.hand_id && pre.call_seq.checked_add(1) == Some(post.call_seq)
            }
            Self::NextHand => {
                pre.hand_id.checked_add(1) == Some(post.hand_id) && post.call_seq == 0
            }
        }
    }
}

impl ProofStatus {
    /// Jobs in these states still consume the bounded tentative window and may
    /// make forward progress. Finalized and permanently failed jobs are durable
    /// history, not live queue capacity.
    pub const fn is_unconfirmed(self) -> bool {
        !matches!(self, Self::Finalized | Self::PermanentFailure)
    }

    pub const fn contributes_finality_lag(self) -> bool {
        !matches!(self, Self::Finalized)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ProvingFence {
    pub attempt: u32,
    pub token: Digest,
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ProvingLease {
    pub fence: ProvingFence,
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ProofJob {
    pub job_id: Digest,
    pub circuit_id: Digest,
    pub manifest_digest: Digest,
    pub overlay_circuit_id: Option<Digest>,
    pub overlay_manifest_digest: Option<Digest>,
    pub proving_payload_digest: Digest,
    pub pre_head: LogicalHead,
    pub post_head: LogicalHead,
    pub expected_aleo_head: ExpectedAleoHead,
    pub status: ProofStatus,
    pub attempts: u32,
    pub proving_lease: Option<ProvingLease>,
    pub accepted_at: u64,
    pub updated_at: u64,
    pub proof_digest: Option<Digest>,
    pub aleo_transaction_id: Option<String>,
    pub finalized_block_height: Option<u32>,
    pub finalized_block_hash: Option<Digest>,
    pub finalized_state_root: Option<Digest>,
    pub finalized_confirmation_depth: Option<u32>,
    pub finalized_execution_status: Option<AleoExecutionStatus>,
    pub error: Option<String>,
}

impl ProofJob {
    fn validate_new(&self) -> Result<()> {
        self.pre_head.validate()?;
        self.post_head.validate()?;
        self.expected_aleo_head.validate()?;
        if !nonzero(self.job_id)
            || !nonzero(self.circuit_id)
            || !nonzero(self.manifest_digest)
            || !nonzero(self.proving_payload_digest)
            || self.overlay_circuit_id.is_some() != self.overlay_manifest_digest.is_some()
            || self.overlay_circuit_id == Some([0; 32])
            || self.overlay_manifest_digest == Some([0; 32])
            || self
                .overlay_manifest_digest
                .is_some_and(|digest| digest != self.manifest_digest)
        {
            return Err(FinalityError::Invalid(
                "proof job has an incomplete or zero identity".into(),
            ));
        }
        if self.status != ProofStatus::Accepted
            || self.attempts != 0
            || self.proof_digest.is_some()
            || self.proving_lease.is_some()
            || self.aleo_transaction_id.is_some()
            || self.finalized_block_height.is_some()
            || self.finalized_block_hash.is_some()
            || self.finalized_state_root.is_some()
            || self.finalized_confirmation_depth.is_some()
            || self.finalized_execution_status.is_some()
            || self.error.is_some()
            || self.updated_at != self.accepted_at
        {
            return Err(FinalityError::Invalid(
                "new proof job lifecycle is not canonical".into(),
            ));
        }
        if self.pre_head.table_id != self.post_head.table_id
            || !(HeadProgression::SameHand.validate(self.pre_head, self.post_head)
                || HeadProgression::NextHand.validate(self.pre_head, self.post_head))
            || self.expected_aleo_head.logical != self.post_head
            || self.expected_aleo_head.circuit_id != self.circuit_id
            || self.expected_aleo_head.manifest_digest != self.manifest_digest
        {
            return Err(FinalityError::Invalid(
                "proof job is not one contiguous, consistently identified transition".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TableState {
    pub table_id: Digest,
    pub confirmed_head: AleoTableHead,
    pub tentative_head: LogicalHead,
    pub frozen_reason: Option<String>,
}

impl TableState {
    pub fn is_frozen(&self) -> bool {
        self.frozen_reason.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Config {
    pub max_unconfirmed_per_table: u32,
    pub max_unconfirmed_global: u32,
    pub max_proving_attempts: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_unconfirmed_per_table: DEFAULT_MAX_UNCONFIRMED_PER_TABLE,
            max_unconfirmed_global: DEFAULT_MAX_UNCONFIRMED_GLOBAL,
            max_proving_attempts: DEFAULT_MAX_PROVING_ATTEMPTS,
        }
    }
}

impl Config {
    fn validate(self) -> Result<()> {
        if self.max_unconfirmed_per_table == 0
            || self.max_unconfirmed_global == 0
            || self.max_unconfirmed_per_table > self.max_unconfirmed_global
            || self.max_proving_attempts == 0
        {
            return Err(FinalityError::Invalid(
                "bounded asynchronous limits are invalid".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileOutcome {
    Finalized,
    Frozen,
}

/// Evidence returned only when a destructive or terminal operation is based
/// on an exact, fully drained Aleo-confirmed head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfirmedBarrier {
    pub table_id: Digest,
    pub head: AleoTableHead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum ConfirmedOperation {
    Timeout,
    TerminalSettlement,
    CustodyRelease,
    Withdrawal,
    NextHand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfirmedAuthorization {
    pub operation: ConfirmedOperation,
    pub barrier: ConfirmedBarrier,
    pub observed_finalized_height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableStatus {
    pub table_id: Digest,
    pub confirmed_head: AleoTableHead,
    pub tentative_head: LogicalHead,
    pub finality_lag: u32,
    pub unresolved_jobs: u32,
    pub frozen_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct FinalityState {
    config: Config,
    tables: BTreeMap<Digest, TableState>,
    jobs: BTreeMap<Digest, ProofJob>,
}

impl Default for FinalityState {
    fn default() -> Self {
        Self::new(Config::default()).expect("default finality limits are valid")
    }
}

impl FinalityState {
    pub fn new(config: Config) -> Result<Self> {
        config.validate()?;
        Ok(Self {
            config,
            tables: BTreeMap::new(),
            jobs: BTreeMap::new(),
        })
    }

    pub const fn config(&self) -> Config {
        self.config
    }

    /// Change admission limits only while the speculative window is fully
    /// drained. This makes a persisted configuration change unambiguous across
    /// restart and prevents shrinking a window underneath live proof jobs.
    pub fn reconfigure(&mut self, config: Config) -> Result<()> {
        config.validate()?;
        if self.global_unconfirmed_count() != 0 {
            return Err(FinalityError::Barrier(
                "cannot reconfigure finality while proof jobs are unresolved".into(),
            ));
        }
        self.config = config;
        Ok(())
    }

    pub fn table(&self, table_id: Digest) -> Option<&TableState> {
        self.tables.get(&table_id)
    }

    pub fn job(&self, job_id: Digest) -> Option<&ProofJob> {
        self.jobs.get(&job_id)
    }

    pub fn register_table(&mut self, confirmed_head: AleoTableHead) -> Result<()> {
        confirmed_head.validate()?;
        let table_id = confirmed_head.logical.table_id;
        if self.tables.contains_key(&table_id) {
            return Err(FinalityError::Invalid("table is already registered".into()));
        }
        self.tables.insert(
            table_id,
            TableState {
                table_id,
                confirmed_head,
                tentative_head: confirmed_head.logical,
                frozen_reason: None,
            },
        );
        Ok(())
    }

    /// Admit after the relation payload is durable. The caller must commit the
    /// payload, job and corresponding tentative poker state atomically.
    pub fn admit(&mut self, job: ProofJob) -> Result<()> {
        job.validate_new()?;
        if self.jobs.contains_key(&job.job_id) {
            return Err(FinalityError::Invalid("proof job ID is occupied".into()));
        }
        if self.global_unconfirmed_count() >= self.config.max_unconfirmed_global {
            return Err(FinalityError::Invalid(
                "global tentative window is full".into(),
            ));
        }
        let table_id = job.pre_head.table_id;
        if self.table_unconfirmed_count(table_id) >= self.config.max_unconfirmed_per_table {
            return Err(FinalityError::Invalid(
                "table tentative window is full".into(),
            ));
        }
        let table = self
            .tables
            .get_mut(&table_id)
            .ok_or(FinalityError::UnknownTable)?;
        if let Some(reason) = &table.frozen_reason {
            return Err(FinalityError::Frozen(reason.clone()));
        }
        if table.tentative_head != job.pre_head {
            return Err(FinalityError::Invalid(
                "proof pre-head differs from the tentative head".into(),
            ));
        }
        if self.jobs.values().any(|existing| {
            existing.pre_head.table_id == table_id
                && existing.post_head.hand_id == job.post_head.hand_id
                && existing.post_head.call_seq == job.post_head.call_seq
        }) {
            return Err(FinalityError::Invalid(
                "table sequence slot already contains a relation".into(),
            ));
        }
        table.tentative_head = job.post_head;
        self.jobs.insert(job.job_id, job);
        Ok(())
    }

    pub fn next_provable_for_circuit(
        &self,
        circuit_id: Digest,
        now: u64,
        retry_base_seconds: u64,
        retry_max_seconds: u64,
    ) -> Option<Digest> {
        self.jobs
            .values()
            .filter(|job| {
                if self
                    .tables
                    .get(&job.pre_head.table_id)
                    .is_none_or(TableState::is_frozen)
                {
                    return false;
                }
                if job.circuit_id != circuit_id || job.attempts >= self.config.max_proving_attempts
                {
                    return false;
                }
                match job.status {
                    ProofStatus::Accepted => true,
                    ProofStatus::RetryableFailure => {
                        let exponent = job.attempts.saturating_sub(1).min(31);
                        let delay = retry_base_seconds
                            .saturating_mul(1u64 << exponent)
                            .min(retry_max_seconds);
                        now >= job.updated_at.saturating_add(delay)
                    }
                    _ => false,
                }
            })
            .min_by_key(|job| (job.accepted_at, job.job_id))
            .map(|job| job.job_id)
    }

    pub fn next_provable_for_binding(
        &self,
        circuit_id: Digest,
        manifest_digest: Digest,
        overlay_circuit_id: Option<Digest>,
        overlay_manifest_digest: Option<Digest>,
        now: u64,
        retry_base_seconds: u64,
        retry_max_seconds: u64,
    ) -> Option<Digest> {
        self.jobs
            .values()
            .filter(|job| {
                if self
                    .tables
                    .get(&job.pre_head.table_id)
                    .is_none_or(TableState::is_frozen)
                {
                    return false;
                }
                if job.circuit_id != circuit_id
                    || job.manifest_digest != manifest_digest
                    || job.overlay_circuit_id != overlay_circuit_id
                    || job.overlay_manifest_digest != overlay_manifest_digest
                    || job.attempts >= self.config.max_proving_attempts
                {
                    return false;
                }
                match job.status {
                    ProofStatus::Accepted => true,
                    ProofStatus::RetryableFailure => {
                        let exponent = job.attempts.saturating_sub(1).min(31);
                        let delay = retry_base_seconds
                            .saturating_mul(1u64 << exponent)
                            .min(retry_max_seconds);
                        now >= job.updated_at.saturating_add(delay)
                    }
                    _ => false,
                }
            })
            .min_by_key(|job| (job.accepted_at, job.job_id))
            .map(|job| job.job_id)
    }

    pub fn claim_for_proving(
        &mut self,
        job_id: Digest,
        token: Digest,
        now: u64,
        lease_seconds: u64,
    ) -> Result<ProvingLease> {
        if !nonzero(token) || lease_seconds == 0 {
            return Err(FinalityError::Invalid(
                "proving lease token or duration is not canonical".into(),
            ));
        }
        let expires_at = now
            .checked_add(lease_seconds)
            .ok_or_else(|| FinalityError::Invalid("proving lease expiry overflow".into()))?;
        let max_attempts = self.config.max_proving_attempts;
        let job = self.job_mut(job_id)?;
        if !matches!(
            job.status,
            ProofStatus::Accepted | ProofStatus::RetryableFailure
        ) {
            return Err(FinalityError::Invalid("job cannot enter Proving".into()));
        }
        if job.attempts >= max_attempts {
            return Err(FinalityError::Invalid(
                "job exhausted proving attempts".into(),
            ));
        }
        job.status = ProofStatus::Proving;
        job.attempts += 1;
        let lease = ProvingLease {
            fence: ProvingFence {
                attempt: job.attempts,
                token,
            },
            expires_at,
        };
        job.proving_lease = Some(lease.clone());
        job.updated_at = now;
        job.error = None;
        Ok(lease)
    }

    pub fn renew_proving_lease(
        &mut self,
        job_id: Digest,
        fence: &ProvingFence,
        now: u64,
        lease_seconds: u64,
    ) -> Result<ProvingLease> {
        if lease_seconds == 0 {
            return Err(FinalityError::Invalid(
                "proving lease duration is zero".into(),
            ));
        }
        let expires_at = now
            .checked_add(lease_seconds)
            .ok_or_else(|| FinalityError::Invalid("proving lease expiry overflow".into()))?;
        let job = self.job_mut(job_id)?;
        Self::validate_proving_fence(job, fence, now)?;
        let lease = ProvingLease {
            fence: fence.clone(),
            expires_at,
        };
        job.proving_lease = Some(lease.clone());
        job.updated_at = now;
        Ok(lease)
    }

    pub fn record_proved(
        &mut self,
        job_id: Digest,
        fence: &ProvingFence,
        proof_digest: Digest,
        now: u64,
    ) -> Result<()> {
        if !nonzero(proof_digest) {
            return Err(FinalityError::Invalid("proof digest is zero".into()));
        }
        let job = self.job_mut(job_id)?;
        Self::validate_proving_fence(job, fence, now)?;
        job.status = ProofStatus::Proved;
        job.proving_lease = None;
        job.proof_digest = Some(proof_digest);
        job.updated_at = now;
        Ok(())
    }

    pub fn next_submittable(&self, table_id: Digest) -> Option<&ProofJob> {
        let confirmed = self.tables.get(&table_id)?.confirmed_head.logical;
        self.jobs.values().find(|job| {
            job.pre_head == confirmed
                && job.status == ProofStatus::Proved
                && job.proof_digest.is_some()
        })
    }

    /// Return one proof that can be submitted without skipping any table's
    /// confirmed head. The ordering is deterministic because jobs are stored
    /// in a `BTreeMap`; callers may use this to drive a single durable
    /// submission worker without knowing the set of table IDs in advance.
    pub fn next_submittable_any(&self) -> Option<&ProofJob> {
        self.jobs.values().find(|job| {
            self.tables
                .get(&job.pre_head.table_id)
                .is_some_and(|table| table.confirmed_head.logical == job.pre_head)
                && job.status == ProofStatus::Proved
                && job.proof_digest.is_some()
        })
    }

    /// Snapshot job identities in one status for adapter workers. Returning
    /// owned IDs prevents network or execution work from borrowing the
    /// finality state across a long-running external operation.
    pub fn job_ids_with_status(&self, status: ProofStatus) -> Vec<Digest> {
        self.jobs
            .values()
            .filter(|job| job.status == status)
            .map(|job| job.job_id)
            .collect()
    }

    pub fn record_prepared(&mut self, job_id: Digest, now: u64) -> Result<()> {
        let pre_head = self
            .jobs
            .get(&job_id)
            .ok_or(FinalityError::UnknownJob)?
            .pre_head;
        let table = self
            .tables
            .get(&pre_head.table_id)
            .ok_or(FinalityError::UnknownTable)?;
        if table.confirmed_head.logical != pre_head {
            return Err(FinalityError::Invalid(
                "transaction preparation would skip the confirmed head".into(),
            ));
        }
        let job = self.job_mut(job_id)?;
        if job.status != ProofStatus::Proved || job.proof_digest.is_none() {
            return Err(FinalityError::Invalid(
                "job is not ready for preparation".into(),
            ));
        }
        job.status = ProofStatus::Prepared;
        job.updated_at = now;
        Ok(())
    }

    pub fn record_submitted(
        &mut self,
        job_id: Digest,
        transaction_id: String,
        now: u64,
    ) -> Result<()> {
        if transaction_id.is_empty() {
            return Err(FinalityError::Invalid(
                "Aleo transaction ID is empty".into(),
            ));
        }
        let pre_head = self
            .jobs
            .get(&job_id)
            .ok_or(FinalityError::UnknownJob)?
            .pre_head;
        let table = self
            .tables
            .get(&pre_head.table_id)
            .ok_or(FinalityError::UnknownTable)?;
        if table.confirmed_head.logical != pre_head {
            return Err(FinalityError::Invalid(
                "submission would skip the confirmed head".into(),
            ));
        }
        let job = self.job_mut(job_id)?;
        if job.status != ProofStatus::Prepared || job.proof_digest.is_none() {
            return Err(FinalityError::Invalid(
                "job is not ready for submission".into(),
            ));
        }
        job.status = ProofStatus::Submitted;
        job.aleo_transaction_id = Some(transaction_id);
        job.updated_at = now;
        Ok(())
    }

    /// Reconcile the exact submitted transaction and all fields of the Aleo
    /// mapping value. An exact transaction with a different mapping freezes the
    /// table and returns `Frozen`; it is never silently accepted or rewound.
    pub fn reconcile_finalized(
        &mut self,
        job_id: Digest,
        observation: &AleoFinalityObservation,
        now: u64,
    ) -> Result<ReconcileOutcome> {
        observation.validate()?;
        let (table_id, pre_head, expected, submitted_id) = {
            let job = self.jobs.get(&job_id).ok_or(FinalityError::UnknownJob)?;
            if job.status != ProofStatus::Submitted {
                return Err(FinalityError::Invalid("job is not Submitted".into()));
            }
            (
                job.pre_head.table_id,
                job.pre_head,
                job.expected_aleo_head,
                job.aleo_transaction_id.clone().ok_or_else(|| {
                    FinalityError::Invalid("submitted job has no transaction ID".into())
                })?,
            )
        };
        if submitted_id != observation.transaction_id {
            return Err(FinalityError::Invalid(
                "finality observation belongs to a different transaction".into(),
            ));
        }
        let table = self
            .tables
            .get(&table_id)
            .ok_or(FinalityError::UnknownTable)?;
        if table.confirmed_head.logical != pre_head {
            return Err(FinalityError::Invalid(
                "finality observation is not the next confirmed transition".into(),
            ));
        }

        if observation.execution_status != AleoExecutionStatus::Accepted {
            let reason = format!(
                "submitted Aleo transaction reached terminal status {:?} in block {}",
                observation.execution_status, observation.block_height
            );
            let job = self.job_mut(job_id)?;
            job.finalized_block_height = Some(observation.block_height);
            job.finalized_block_hash = Some(observation.block_hash);
            job.finalized_state_root = Some(observation.state_root);
            job.finalized_confirmation_depth = Some(observation.confirmation_depth);
            job.finalized_execution_status = Some(observation.execution_status);
            self.freeze_job_and_table(job_id, table_id, reason, now)?;
            return Ok(ReconcileOutcome::Frozen);
        }
        let observed_head = observation
            .table_head
            .expect("validated accepted observation carries a table head");
        if observed_head.logical.table_id != table_id {
            return Err(FinalityError::Invalid(
                "finality observation table_head belongs to a different table".into(),
            ));
        }
        let expected_head = expected.finalized_at(observation.block_height);
        if expected_head.as_ref().is_err() || expected_head.as_ref().ok() != Some(&observed_head) {
            let reason = match expected_head {
                Ok(expected_head) => format!(
                    "Aleo table_head mismatch after finalized transaction: expected {expected_head:?}, observed {observed_head:?}"
                ),
                Err(error) => format!("invalid finalized Aleo height: {error}"),
            };
            self.freeze_job_and_table(job_id, table_id, reason, now)?;
            return Ok(ReconcileOutcome::Frozen);
        }

        self.tables
            .get_mut(&table_id)
            .ok_or(FinalityError::UnknownTable)?
            .confirmed_head = observed_head;
        let job = self.job_mut(job_id)?;
        job.status = ProofStatus::Finalized;
        job.finalized_block_height = Some(observation.block_height);
        job.finalized_block_hash = Some(observation.block_hash);
        job.finalized_state_root = Some(observation.state_root);
        job.finalized_confirmation_depth = Some(observation.confirmation_depth);
        job.finalized_execution_status = Some(observation.execution_status);
        job.updated_at = now;
        job.error = None;
        Ok(ReconcileOutcome::Finalized)
    }

    pub fn record_retryable_failure(
        &mut self,
        job_id: Digest,
        fence: &ProvingFence,
        error: String,
        now: u64,
    ) -> Result<()> {
        let exhausted = self
            .jobs
            .get(&job_id)
            .ok_or(FinalityError::UnknownJob)?
            .attempts
            >= self.config.max_proving_attempts;
        if exhausted {
            return self.record_permanent_failure(
                job_id,
                fence,
                format!(
                    "proof exhausted {} attempts: {error}",
                    self.config.max_proving_attempts
                ),
                now,
            );
        }
        let job = self.job_mut(job_id)?;
        Self::validate_proving_fence(job, fence, now)?;
        job.status = ProofStatus::RetryableFailure;
        job.proving_lease = None;
        job.updated_at = now;
        job.error = Some(error);
        job.proof_digest = None;
        Ok(())
    }

    pub fn record_permanent_failure(
        &mut self,
        job_id: Digest,
        fence: &ProvingFence,
        error: String,
        now: u64,
    ) -> Result<()> {
        let job = self.jobs.get(&job_id).ok_or(FinalityError::UnknownJob)?;
        Self::validate_proving_fence(job, fence, now)?;
        let table_id = job.pre_head.table_id;
        self.freeze_job_and_table(job_id, table_id, error, now)
    }

    pub fn recover_after_restart(&mut self) {
        // A persisted lease remains authoritative across restart. Reclaim only
        // through `expire_proving_leases`, which advances the attempt fence.
    }

    pub fn expire_proving_leases(&mut self, now: u64) -> Result<Vec<Digest>> {
        let expired = self
            .jobs
            .values()
            .filter(|job| {
                job.status == ProofStatus::Proving
                    && job
                        .proving_lease
                        .as_ref()
                        .is_some_and(|lease| lease.expires_at <= now)
            })
            .map(|job| job.job_id)
            .collect::<Vec<_>>();
        for job_id in &expired {
            let (table_id, exhausted) = {
                let job = self.jobs.get(job_id).ok_or(FinalityError::UnknownJob)?;
                (
                    job.pre_head.table_id,
                    job.attempts >= self.config.max_proving_attempts,
                )
            };
            if exhausted {
                self.freeze_job_and_table(
                    *job_id,
                    table_id,
                    "proving lease expired after the final allowed attempt".into(),
                    now,
                )?;
            } else {
                let job = self.job_mut(*job_id)?;
                job.status = ProofStatus::RetryableFailure;
                job.proving_lease = None;
                job.updated_at = now;
                job.error = Some("proving lease expired".into());
                job.proof_digest = None;
            }
        }
        Ok(expired)
    }

    /// Require an exact chain observation and a completely drained tentative
    /// window before timeout, terminal settlement, custody release, withdrawal
    /// of reserved funds, or the next hand can proceed.
    pub fn confirmed_barrier(
        &self,
        table_id: Digest,
        observed_head: AleoTableHead,
    ) -> Result<ConfirmedBarrier> {
        observed_head.validate()?;
        let table = self
            .tables
            .get(&table_id)
            .ok_or(FinalityError::UnknownTable)?;
        if let Some(reason) = &table.frozen_reason {
            return Err(FinalityError::Frozen(reason.clone()));
        }
        if table.tentative_head != table.confirmed_head.logical {
            return Err(FinalityError::Barrier(
                "tentative head is ahead of confirmed head".into(),
            ));
        }
        if self.table_unconfirmed_count(table_id) != 0 {
            return Err(FinalityError::Barrier(
                "table contains unresolved proof jobs".into(),
            ));
        }
        if observed_head != table.confirmed_head {
            return Err(FinalityError::Barrier(
                "observed Aleo table_head differs from the durable confirmed head".into(),
            ));
        }
        Ok(ConfirmedBarrier {
            table_id,
            head: observed_head,
        })
    }

    pub fn authorize_confirmed_operation(
        &self,
        operation: ConfirmedOperation,
        table_id: Digest,
        observed_head: AleoTableHead,
        observed_finalized_height: u32,
    ) -> Result<ConfirmedAuthorization> {
        if observed_finalized_height == 0 {
            return Err(FinalityError::Barrier(
                "observed Aleo finalized height is zero".into(),
            ));
        }
        if operation == ConfirmedOperation::Timeout
            && observed_finalized_height <= observed_head.deadline_height
        {
            return Err(FinalityError::Barrier(
                "authenticated Aleo height has not passed the table deadline".into(),
            ));
        }
        Ok(ConfirmedAuthorization {
            operation,
            barrier: self.confirmed_barrier(table_id, observed_head)?,
            observed_finalized_height,
        })
    }

    pub fn table_status(&self, table_id: Digest) -> Result<TableStatus> {
        let table = self
            .tables
            .get(&table_id)
            .ok_or(FinalityError::UnknownTable)?;
        let unresolved_jobs = self.table_unconfirmed_count(table_id);
        Ok(TableStatus {
            table_id,
            confirmed_head: table.confirmed_head,
            tentative_head: table.tentative_head,
            // A job is one authenticated head progression. Counting durable
            // non-finalized jobs stays correct across NextHand where call_seq
            // resets, and continues to expose divergence on a frozen table.
            finality_lag: self.table_finality_lag(table_id),
            unresolved_jobs,
            frozen_reason: table.frozen_reason.clone(),
        })
    }

    pub fn job_for_post_head(&self, table_id: Digest, post_head: LogicalHead) -> Option<&ProofJob> {
        self.jobs
            .values()
            .find(|job| job.post_head.table_id == table_id && job.post_head == post_head)
    }

    pub fn table_unconfirmed_count(&self, table_id: Digest) -> u32 {
        self.jobs
            .values()
            .filter(|job| job.pre_head.table_id == table_id && job.status.is_unconfirmed())
            .count()
            .try_into()
            .unwrap_or(u32::MAX)
    }

    pub fn global_unconfirmed_count(&self) -> u32 {
        self.jobs
            .values()
            .filter(|job| job.status.is_unconfirmed())
            .count()
            .try_into()
            .unwrap_or(u32::MAX)
    }

    fn table_finality_lag(&self, table_id: Digest) -> u32 {
        self.jobs
            .values()
            .filter(|job| {
                job.pre_head.table_id == table_id && job.status.contributes_finality_lag()
            })
            .count()
            .try_into()
            .unwrap_or(u32::MAX)
    }

    fn freeze_job_and_table(
        &mut self,
        job_id: Digest,
        table_id: Digest,
        reason: String,
        now: u64,
    ) -> Result<()> {
        let failed = self.job(job_id).ok_or(FinalityError::UnknownJob)?;
        if failed.status == ProofStatus::Finalized {
            return Err(FinalityError::Invalid("finalized job cannot fail".into()));
        }
        if failed.pre_head.table_id != table_id {
            return Err(FinalityError::Invalid(
                "failed job belongs to a different table".into(),
            ));
        }
        self.tables
            .get_mut(&table_id)
            .ok_or(FinalityError::UnknownTable)?
            .frozen_reason = Some(reason.clone());
        // Every later tentative transition depends on the failed head. They
        // cannot be safely proved or submitted, but remain durable audit
        // records and the tentative head is deliberately not rewound.
        for job in self.jobs.values_mut().filter(|candidate| {
            candidate.pre_head.table_id == table_id && candidate.status != ProofStatus::Finalized
        }) {
            job.status = ProofStatus::PermanentFailure;
            job.proving_lease = None;
            job.updated_at = now;
            job.error = Some(reason.clone());
        }
        Ok(())
    }

    fn job_mut(&mut self, job_id: Digest) -> Result<&mut ProofJob> {
        self.jobs.get_mut(&job_id).ok_or(FinalityError::UnknownJob)
    }

    fn validate_proving_fence(job: &ProofJob, fence: &ProvingFence, now: u64) -> Result<()> {
        if job.status != ProofStatus::Proving {
            return Err(FinalityError::Invalid("job is not Proving".into()));
        }
        let lease = job
            .proving_lease
            .as_ref()
            .ok_or_else(|| FinalityError::Invalid("Proving job has no lease".into()))?;
        if &lease.fence != fence {
            return Err(FinalityError::Invalid("stale proving attempt fence".into()));
        }
        if lease.expires_at <= now {
            return Err(FinalityError::Invalid("proving lease has expired".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: u8) -> Digest {
        [value; 32]
    }

    fn logical(seq: u32, value: u8) -> LogicalHead {
        LogicalHead {
            table_id: d(1),
            hand_id: 7,
            call_seq: seq,
            state_root: d(value),
            lifecycle_root: d(value + 1),
            overlay_root: d(value + 2),
            transition_commitment: d(value + 3),
        }
    }

    fn confirmed(seq: u32, value: u8, block: u32) -> AleoTableHead {
        AleoTableHead {
            logical: logical(seq, value),
            rules_commitment: d(40),
            fee_config_hash: d(41),
            overlay_status: 0,
            overlay_action: 0,
            overlay_opening_root: [0; 32],
            deadline_height: block + 10,
            last_circuit_id: d(42),
            last_manifest_digest: d(43),
        }
    }

    fn job(id: u8, pre: LogicalHead, post: LogicalHead) -> ProofJob {
        let circuit_id = d(id + 20);
        let manifest_digest = d(id + 30);
        ProofJob {
            job_id: d(id),
            circuit_id,
            manifest_digest,
            overlay_circuit_id: None,
            overlay_manifest_digest: None,
            proving_payload_digest: d(id + 10),
            pre_head: pre,
            post_head: post,
            expected_aleo_head: ExpectedAleoHead {
                logical: post,
                rules_commitment: d(40),
                fee_config_hash: d(41),
                overlay_status: 0,
                overlay_action: 0,
                overlay_opening_root: [0; 32],
                timeout_blocks: 10,
                circuit_id,
                manifest_digest,
            },
            status: ProofStatus::Accepted,
            attempts: 0,
            proving_lease: None,
            accepted_at: 100,
            updated_at: 100,
            proof_digest: None,
            aleo_transaction_id: None,
            finalized_block_height: None,
            finalized_block_hash: None,
            finalized_state_root: None,
            finalized_confirmation_depth: None,
            finalized_execution_status: None,
            error: None,
        }
    }

    fn observation(
        transaction_id: &str,
        height: u32,
        head: AleoTableHead,
    ) -> AleoFinalityObservation {
        AleoFinalityObservation {
            transaction_id: transaction_id.into(),
            block_height: height,
            block_hash: d(98),
            state_root: d(99),
            confirmation_depth: 3,
            execution_status: AleoExecutionStatus::Accepted,
            table_head: Some(head),
        }
    }

    fn prove_and_submit(state: &mut FinalityState, id: u8, tx: &str) {
        let lease = state.claim_for_proving(d(id), d(70 + id), 101, 30).unwrap();
        state
            .record_proved(d(id), &lease.fence, d(90 + id), 102)
            .unwrap();
        state.record_prepared(d(id), 103).unwrap();
        state.record_submitted(d(id), tx.into(), 104).unwrap();
    }

    #[test]
    fn proving_may_finish_out_of_order_but_submission_is_ordered() {
        let mut state = FinalityState::default();
        let h0 = confirmed(20, 2, 90);
        let first = job(1, h0.logical, logical(21, 6));
        let second = job(2, first.post_head, logical(22, 10));
        state.register_table(h0).unwrap();
        state.admit(first).unwrap();
        state.admit(second).unwrap();

        let second_lease = state.claim_for_proving(d(2), d(72), 101, 30).unwrap();
        state
            .record_proved(d(2), &second_lease.fence, d(92), 102)
            .unwrap();
        assert!(state.next_submittable(d(1)).is_none());

        let first_lease = state.claim_for_proving(d(1), d(71), 103, 30).unwrap();
        state
            .record_proved(d(1), &first_lease.fence, d(91), 104)
            .unwrap();
        assert_eq!(state.next_submittable(d(1)).unwrap().job_id, d(1));
    }

    #[test]
    fn exact_mapping_and_authenticated_height_advance_confirmed_head() {
        let mut state = FinalityState::default();
        let h0 = confirmed(20, 2, 90);
        let first = job(1, h0.logical, logical(21, 6));
        let expected = first.expected_aleo_head.finalized_at(200).unwrap();
        state.register_table(h0).unwrap();
        state.admit(first).unwrap();
        prove_and_submit(&mut state, 1, "at1transition21");

        assert_eq!(
            state
                .reconcile_finalized(d(1), &observation("at1transition21", 200, expected), 105)
                .unwrap(),
            ReconcileOutcome::Finalized
        );
        assert_eq!(state.table(d(1)).unwrap().confirmed_head, expected);
        assert_eq!(state.job(d(1)).unwrap().finalized_block_height, Some(200));
        assert_eq!(state.job(d(1)).unwrap().finalized_block_hash, Some(d(98)));
        assert_eq!(state.job(d(1)).unwrap().finalized_state_root, Some(d(99)));
        assert_eq!(
            state.job(d(1)).unwrap().finalized_confirmation_depth,
            Some(3)
        );
        assert_eq!(
            state.job(d(1)).unwrap().finalized_execution_status,
            Some(AleoExecutionStatus::Accepted)
        );
    }

    #[test]
    fn rejected_transaction_is_terminal_and_freezes_without_rewind() {
        let mut state = FinalityState::default();
        let h0 = confirmed(20, 2, 90);
        let post = logical(21, 6);
        state.register_table(h0).unwrap();
        state.admit(job(1, h0.logical, post)).unwrap();
        prove_and_submit(&mut state, 1, "at1transition21");
        let rejected = AleoFinalityObservation {
            transaction_id: "at1transition21".into(),
            block_height: 200,
            block_hash: d(98),
            state_root: d(99),
            confirmation_depth: 3,
            execution_status: AleoExecutionStatus::Rejected,
            table_head: None,
        };
        assert_eq!(
            state.reconcile_finalized(d(1), &rejected, 105).unwrap(),
            ReconcileOutcome::Frozen
        );
        assert_eq!(state.table(d(1)).unwrap().confirmed_head, h0);
        assert_eq!(state.table(d(1)).unwrap().tentative_head, post);
        assert_eq!(
            state.job(d(1)).unwrap().status,
            ProofStatus::PermanentFailure
        );
        assert_eq!(
            state.job(d(1)).unwrap().finalized_execution_status,
            Some(AleoExecutionStatus::Rejected)
        );
    }

    #[test]
    fn observation_shape_cannot_mix_failed_execution_and_post_state() {
        let head = confirmed(20, 2, 90);
        let invalid = AleoFinalityObservation {
            transaction_id: "at1failed".into(),
            block_height: 200,
            block_hash: d(98),
            state_root: d(99),
            confirmation_depth: 3,
            execution_status: AleoExecutionStatus::Aborted,
            table_head: Some(head),
        };
        assert!(matches!(invalid.validate(), Err(FinalityError::Invalid(_))));
    }

    #[test]
    fn finality_config_changes_only_after_window_drains() {
        let strict = Config {
            max_unconfirmed_per_table: 1,
            max_unconfirmed_global: 64,
            max_proving_attempts: 8,
        };
        let responsive = Config {
            max_unconfirmed_per_table: 2,
            max_unconfirmed_global: 64,
            max_proving_attempts: 8,
        };
        let h0 = confirmed(20, 2, 90);
        let mut state = FinalityState::new(strict).unwrap();
        state.register_table(h0).unwrap();
        state.admit(job(1, h0.logical, logical(21, 6))).unwrap();
        assert!(matches!(
            state.reconfigure(responsive),
            Err(FinalityError::Barrier(_))
        ));

        prove_and_submit(&mut state, 1, "at1transition21");
        let expected = state
            .job(d(1))
            .unwrap()
            .expected_aleo_head
            .finalized_at(200)
            .unwrap();
        state
            .reconcile_finalized(d(1), &observation("at1transition21", 200, expected), 105)
            .unwrap();
        state.reconfigure(responsive).unwrap();
        assert_eq!(state.config(), responsive);
    }

    #[test]
    fn finalized_transaction_with_wrong_mapping_freezes_without_rewind() {
        let mut state = FinalityState::default();
        let h0 = confirmed(20, 2, 90);
        let post = logical(21, 6);
        state.register_table(h0).unwrap();
        state.admit(job(1, h0.logical, post)).unwrap();
        prove_and_submit(&mut state, 1, "at1transition21");

        let mut wrong = state
            .job(d(1))
            .unwrap()
            .expected_aleo_head
            .finalized_at(200)
            .unwrap();
        wrong.logical.state_root = d(99);
        assert_eq!(
            state
                .reconcile_finalized(d(1), &observation("at1transition21", 200, wrong), 105)
                .unwrap(),
            ReconcileOutcome::Frozen
        );
        let table = state.table(d(1)).unwrap();
        assert!(table.is_frozen());
        assert_eq!(table.confirmed_head, h0);
        assert_eq!(table.tentative_head, post);
    }

    #[test]
    fn barrier_requires_drained_window_and_exact_chain_head() {
        let mut state = FinalityState::default();
        let h0 = confirmed(20, 2, 90);
        state.register_table(h0).unwrap();
        assert!(state.confirmed_barrier(d(1), h0).is_ok());

        let first = job(1, h0.logical, logical(21, 6));
        let expected = first.expected_aleo_head.finalized_at(200).unwrap();
        state.admit(first).unwrap();
        assert!(matches!(
            state.confirmed_barrier(d(1), h0),
            Err(FinalityError::Barrier(_))
        ));
        prove_and_submit(&mut state, 1, "at1transition21");
        state
            .reconcile_finalized(d(1), &observation("at1transition21", 200, expected), 105)
            .unwrap();
        assert!(state.confirmed_barrier(d(1), expected).is_ok());

        let mut wrong = expected;
        wrong.deadline_height += 1;
        assert!(matches!(
            state.confirmed_barrier(d(1), wrong),
            Err(FinalityError::Barrier(_))
        ));
    }

    #[test]
    fn destructive_authorization_is_an_exact_typed_confirmed_barrier() {
        let h0 = confirmed(20, 2, 90);
        let mut state = FinalityState::default();
        state.register_table(h0).unwrap();
        let authorization = state
            .authorize_confirmed_operation(ConfirmedOperation::CustodyRelease, d(1), h0, 100)
            .unwrap();
        assert_eq!(authorization.operation, ConfirmedOperation::CustodyRelease);
        assert_eq!(authorization.barrier.head, h0);

        state.admit(job(1, h0.logical, logical(21, 6))).unwrap();
        assert!(matches!(
            state.authorize_confirmed_operation(ConfirmedOperation::NextHand, d(1), h0, 100),
            Err(FinalityError::Barrier(_))
        ));
        let status = state.table_status(d(1)).unwrap();
        assert_eq!(status.finality_lag, 1);
        assert_eq!(status.unresolved_jobs, 1);
    }

    #[test]
    fn timeout_authorization_requires_authenticated_height_after_deadline() {
        let h0 = confirmed(20, 2, 90);
        let mut state = FinalityState::default();
        state.register_table(h0).unwrap();
        assert!(matches!(
            state.authorize_confirmed_operation(ConfirmedOperation::Timeout, d(1), h0, 100),
            Err(FinalityError::Barrier(_))
        ));
        let authorization = state
            .authorize_confirmed_operation(ConfirmedOperation::Timeout, d(1), h0, 101)
            .unwrap();
        assert_eq!(authorization.observed_finalized_height, 101);
    }

    #[test]
    fn next_hand_progression_is_explicit_and_not_an_arbitrary_jump() {
        let h0 = confirmed(20, 2, 90);
        let mut next = logical(0, 6);
        next.hand_id = h0.logical.hand_id + 1;
        let mut state = FinalityState::default();
        state.register_table(h0).unwrap();
        let mut transition = job(1, h0.logical, next);
        transition.expected_aleo_head.logical = next;
        state.admit(transition).unwrap();
        let status = state.table_status(d(1)).unwrap();
        assert_eq!(status.finality_lag, 1);
        assert_eq!(status.unresolved_jobs, 1);

        let mut skipped = logical(0, 10);
        skipped.hand_id = next.hand_id + 2;
        assert!(state.admit(job(2, next, skipped)).is_err());
    }

    #[test]
    fn bounded_window_and_permanent_failure_never_rewind_tentative_state() {
        let mut state = FinalityState::new(Config {
            max_unconfirmed_per_table: 2,
            max_unconfirmed_global: 2,
            max_proving_attempts: 2,
        })
        .unwrap();
        let h0 = confirmed(20, 2, 90);
        let first = job(1, h0.logical, logical(21, 6));
        let second = job(2, first.post_head, logical(22, 10));
        let h2 = second.post_head;
        state.register_table(h0).unwrap();
        state.admit(first).unwrap();
        state.admit(second).unwrap();
        assert!(state.admit(job(3, h2, logical(23, 14))).is_err());
        let lease = state.claim_for_proving(d(1), d(71), 109, 30).unwrap();
        state
            .record_permanent_failure(d(1), &lease.fence, "invalid witness".into(), 110)
            .unwrap();
        let table = state.table(d(1)).unwrap();
        assert!(table.is_frozen());
        assert_eq!(table.confirmed_head, h0);
        assert_eq!(table.tentative_head, h2);
        assert_eq!(
            state.job(d(1)).unwrap().status,
            ProofStatus::PermanentFailure
        );
        assert_eq!(
            state.job(d(2)).unwrap().status,
            ProofStatus::PermanentFailure
        );
        assert_eq!(state.global_unconfirmed_count(), 0);
        let status = state.table_status(d(1)).unwrap();
        assert_eq!(status.finality_lag, 2);
        assert_eq!(status.unresolved_jobs, 0);
        assert!(state.next_provable_for_circuit(d(11), 111, 1, 10).is_none());
    }

    #[test]
    fn restart_preserves_the_persisted_proving_lease() {
        let mut state = FinalityState::default();
        let h0 = confirmed(20, 2, 90);
        state.register_table(h0).unwrap();
        state.admit(job(1, h0.logical, logical(21, 6))).unwrap();
        let lease = state.claim_for_proving(d(1), d(71), 101, 30).unwrap();
        state.recover_after_restart();
        assert_eq!(state.job(d(1)).unwrap().status, ProofStatus::Proving);
        assert_eq!(state.job(d(1)).unwrap().proving_lease, Some(lease));
    }

    #[test]
    fn expired_lease_can_be_reclaimed_and_stale_worker_cannot_write() {
        let mut state = FinalityState::default();
        let h0 = confirmed(20, 2, 90);
        state.register_table(h0).unwrap();
        state.admit(job(1, h0.logical, logical(21, 6))).unwrap();
        let first = state.claim_for_proving(d(1), d(71), 100, 10).unwrap();
        assert!(state.record_proved(d(1), &first.fence, d(91), 110).is_err());
        assert_eq!(state.expire_proving_leases(110).unwrap(), vec![d(1)]);
        let second = state.claim_for_proving(d(1), d(72), 111, 10).unwrap();
        assert_ne!(first.fence, second.fence);
        assert!(state.record_proved(d(1), &first.fence, d(91), 112).is_err());
        state
            .record_proved(d(1), &second.fence, d(92), 112)
            .unwrap();
        assert_eq!(state.job(d(1)).unwrap().proof_digest, Some(d(92)));
    }
}
