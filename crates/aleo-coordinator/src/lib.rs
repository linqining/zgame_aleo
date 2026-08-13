//! Durable storage boundary for bounded asynchronous Aleo finality.
//!
//! The repository writes immutable sidecars before advancing its Borsh
//! snapshot. This makes an orphan sidecar harmless and prevents an accepted
//! proof job from referring to bytes that were never made durable.

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use aleo_finality::{
    AleoTableHead, ConfirmedOperation, Digest, FinalityError, FinalityState, HeadProgression,
    ProofJob, ReconcileOutcome,
};
use blake2::{Blake2b512, Digest as BlakeDigest};
use borsh::{BorshDeserialize, BorshSerialize};
use thiserror::Error;

const SCHEMA_VERSION: u32 = 1;
const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
const MAX_PROOF_BYTES: usize = 4 * 1024 * 1024;
const MAX_TRANSACTION_BYTES: usize = 4 * 1024 * 1024;
const PROVING_PAYLOAD_SCHEMA_VERSION: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum RelationKind {
    CheckContinue,
    CallContinue,
    RaiseContinue,
    BetContinue,
    FoldContinue,
    CheckRoundAdvance,
    FoldUncontestedTerminal,
    BettingTimeoutContinue,
    BettingTimeoutTerminal,
    NextHand,
    ShowdownTerminal,
}

impl RelationKind {
    pub const fn parent_public_input_count(self) -> u16 {
        match self {
            Self::CheckContinue | Self::FoldContinue | Self::BettingTimeoutContinue => 21,
            Self::CallContinue => 22,
            Self::RaiseContinue | Self::BetContinue => 23,
            Self::CheckRoundAdvance => 25,
            Self::FoldUncontestedTerminal | Self::BettingTimeoutTerminal => 28,
            Self::NextHand => 28,
            Self::ShowdownTerminal => 28,
        }
    }

    pub const fn overlay_public_input_count(self) -> Option<u16> {
        match self {
            Self::CheckRoundAdvance => Some(19),
            _ => None,
        }
    }

    pub const fn confirmed_operation(self) -> Option<ConfirmedOperation> {
        match self {
            Self::BettingTimeoutContinue | Self::BettingTimeoutTerminal => {
                Some(ConfirmedOperation::Timeout)
            }
            Self::FoldUncontestedTerminal => Some(ConfirmedOperation::TerminalSettlement),
            Self::ShowdownTerminal => Some(ConfirmedOperation::TerminalSettlement),
            Self::NextHand => Some(ConfirmedOperation::NextHand),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct RelationBinding {
    pub circuit_id: Digest,
    pub manifest_digest: Digest,
    pub public_input_count: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkerBinding {
    pub relation: RelationKind,
    pub parent_circuit_id: Digest,
    pub parent_manifest_digest: Digest,
    pub overlay: Option<(Digest, Digest)>,
}

impl WorkerBinding {
    fn matches_payload(self, payload: &ProvingPayload) -> bool {
        self.relation == payload.relation
            && self.parent_circuit_id == payload.parent.circuit_id
            && self.parent_manifest_digest == payload.parent.manifest_digest
            && self.overlay
                == payload
                    .overlay
                    .as_ref()
                    .map(|binding| (binding.circuit_id, binding.manifest_digest))
    }
}

impl RelationBinding {
    fn validate(&self) -> Result<()> {
        if self.circuit_id == [0; 32]
            || self.manifest_digest == [0; 32]
            || self.public_input_count == 0
        {
            return Err(RepositoryError::Corruption(
                "typed relation binding is not canonical".into(),
            ));
        }
        Ok(())
    }
}

/// Durable, relation-specific proving input. The coordinator deliberately
/// treats `witness` as an opaque codec owned by the Aleo Varuna adapter, while
/// authenticating the scheduling and incremental-state boundary itself.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ProvingPayload {
    pub schema_version: u16,
    pub relation: RelationKind,
    pub parent: RelationBinding,
    pub overlay: Option<RelationBinding>,
    pub pre_head: aleo_finality::LogicalHead,
    pub post_head: aleo_finality::LogicalHead,
    pub witness_codec: u16,
    pub witness: Vec<u8>,
}

impl ProvingPayload {
    pub fn new(
        relation: RelationKind,
        parent: RelationBinding,
        overlay: Option<RelationBinding>,
        pre_head: aleo_finality::LogicalHead,
        post_head: aleo_finality::LogicalHead,
        witness_codec: u16,
        witness: Vec<u8>,
    ) -> Result<Self> {
        let payload = Self {
            schema_version: PROVING_PAYLOAD_SCHEMA_VERSION,
            relation,
            parent,
            overlay,
            pre_head,
            post_head,
            witness_codec,
            witness,
        };
        payload.validate()?;
        Ok(payload)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        borsh::to_vec(self)
            .map_err(|error| RepositoryError::Corruption(format!("encode payload: {error}")))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        validate_len(bytes, MAX_PAYLOAD_BYTES, "typed proving payload")?;
        let payload = Self::try_from_slice(bytes).map_err(|error| {
            RepositoryError::Corruption(format!("decode typed proving payload: {error}"))
        })?;
        payload.validate()?;
        Ok(payload)
    }

    fn validate(&self) -> Result<()> {
        if self.schema_version != PROVING_PAYLOAD_SCHEMA_VERSION {
            return Err(RepositoryError::Corruption(format!(
                "unsupported proving payload schema {}",
                self.schema_version
            )));
        }
        self.parent.validate()?;
        self.pre_head.validate()?;
        self.post_head.validate()?;
        if self.parent.public_input_count != self.relation.parent_public_input_count()
            || self
                .overlay
                .as_ref()
                .map(|binding| binding.public_input_count)
                != self.relation.overlay_public_input_count()
            || self.witness_codec == 0
            || self.witness.is_empty()
        {
            return Err(RepositoryError::Corruption(
                "typed proving payload shape is not canonical".into(),
            ));
        }
        if let Some(overlay) = &self.overlay {
            overlay.validate()?;
        }
        let progression = match self.relation {
            RelationKind::NextHand => HeadProgression::NextHand,
            _ => HeadProgression::SameHand,
        };
        if self.pre_head.table_id != self.post_head.table_id
            || !progression.validate(self.pre_head, self.post_head)
        {
            return Err(RepositoryError::Corruption(
                "typed proving payload is not one contiguous transition".into(),
            ));
        }
        Ok(())
    }

    fn validate_job(&self, job: &ProofJob) -> Result<()> {
        if self.parent.circuit_id != job.circuit_id
            || self.parent.manifest_digest != job.manifest_digest
            || self.overlay.as_ref().map(|binding| binding.circuit_id) != job.overlay_circuit_id
            || self.overlay.as_ref().map(|binding| binding.manifest_digest)
                != job.overlay_manifest_digest
            || self.pre_head != job.pre_head
            || self.post_head != job.post_head
        {
            return Err(RepositoryError::Corruption(
                "typed proving payload differs from proof job binding".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum RepositoryError {
    #[error(transparent)]
    Finality(#[from] FinalityError),
    #[error("repository I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("repository corruption: {0}")]
    Corruption(String),
    #[error("unsupported repository schema {0}")]
    UnsupportedSchema(u32),
    #[error("coordinator adapter: {0}")]
    Adapter(String),
}

pub type Result<T> = std::result::Result<T, RepositoryError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedTransaction {
    pub transaction_id: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProvingFailure {
    Retryable(String),
    Permanent(String),
}

pub trait RelationProver {
    fn binding(&self) -> WorkerBinding;
    fn prove(&mut self, payload: &ProvingPayload) -> std::result::Result<Vec<u8>, ProvingFailure>;
}

pub trait AleoTransactionBuilder {
    fn build_signed(
        &mut self,
        job: &ProofJob,
        payload: &ProvingPayload,
        proof: &[u8],
    ) -> std::result::Result<SignedTransaction, String>;
}

pub trait AleoRpc {
    fn broadcast_exact(&mut self, transaction: &[u8]) -> std::result::Result<(), String>;

    /// Return only evidence whose transaction inclusion and `table_head`
    /// mapping were authenticated at the same finalized Aleo height.
    fn finalized_observation(
        &mut self,
        transaction_id: &str,
        table_id: Digest,
    ) -> std::result::Result<Option<(u32, AleoTableHead)>, String>;
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct SubmissionOutboxEntry {
    pub job_id: Digest,
    pub transaction_id: String,
    pub transaction_digest: Digest,
    pub prepared_at: u64,
    pub updated_at: u64,
    pub broadcast_attempts: u32,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, BorshSerialize, BorshDeserialize)]
struct Snapshot {
    schema_version: u32,
    finality: FinalityState,
    outbox: BTreeMap<Digest, SubmissionOutboxEntry>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            finality: FinalityState::default(),
            outbox: BTreeMap::new(),
        }
    }
}

pub struct Repository {
    root: PathBuf,
    snapshot_path: PathBuf,
    snapshot: Snapshot,
}

impl Repository {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root)?;
        fs::create_dir_all(root.join("payloads"))?;
        fs::create_dir_all(root.join("proofs"))?;
        fs::create_dir_all(root.join("transactions"))?;
        let snapshot_path = root.join("coordinator.borsh");
        let mut snapshot = if snapshot_path.exists() {
            let bytes = fs::read(&snapshot_path)?;
            let decoded = Snapshot::try_from_slice(&bytes).map_err(|error| {
                RepositoryError::Corruption(format!("decode snapshot: {error}"))
            })?;
            if decoded.schema_version != SCHEMA_VERSION {
                return Err(RepositoryError::UnsupportedSchema(decoded.schema_version));
            }
            decoded
        } else {
            Snapshot::default()
        };
        snapshot.finality.recover_after_restart();
        let repository = Self {
            root,
            snapshot_path,
            snapshot,
        };
        repository.persist()?;
        Ok(repository)
    }

    pub const fn finality(&self) -> &FinalityState {
        &self.snapshot.finality
    }

    pub fn outbox(&self, job_id: Digest) -> Option<&SubmissionOutboxEntry> {
        self.snapshot.outbox.get(&job_id)
    }

    pub fn register_table(&mut self, head: AleoTableHead) -> Result<()> {
        let mut candidate = self.snapshot.clone();
        candidate.finality.register_table(head)?;
        self.commit(candidate)
    }

    pub fn run_prover_once<P: RelationProver>(
        &mut self,
        prover: &mut P,
        now: u64,
        retry_base_seconds: u64,
        retry_max_seconds: u64,
    ) -> Result<Option<Digest>> {
        let binding = prover.binding();
        let Some(job_id) =
            self.next_for_worker(binding, now, retry_base_seconds, retry_max_seconds)
        else {
            return Ok(None);
        };
        let payload = self.claim_for_worker(binding, job_id, now)?;
        match prover.prove(&payload) {
            Ok(proof) => {
                self.record_proved(job_id, &proof, now)?;
            }
            Err(ProvingFailure::Retryable(error)) => {
                self.record_retryable_failure(job_id, error, now)?;
            }
            Err(ProvingFailure::Permanent(error)) => {
                self.record_permanent_failure(job_id, error, now)?;
            }
        }
        Ok(Some(job_id))
    }

    pub fn prepare_next_submission<B: AleoTransactionBuilder>(
        &mut self,
        table_id: Digest,
        builder: &mut B,
        now: u64,
    ) -> Result<Option<Digest>> {
        let Some(job_id) = self
            .snapshot
            .finality
            .next_submittable(table_id)
            .map(|job| job.job_id)
        else {
            return Ok(None);
        };
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?
            .clone();
        let payload = self.typed_payload(job_id)?;
        let proof = self.proved_artifact(job_id)?;
        let transaction = builder
            .build_signed(&job, &payload, &proof)
            .map_err(RepositoryError::Adapter)?;
        if transaction.transaction_id.is_empty() || transaction.bytes.is_empty() {
            return Err(RepositoryError::Adapter(
                "transaction builder returned an empty signed transaction".into(),
            ));
        }
        self.prepare_submission(job_id, transaction.transaction_id, &transaction.bytes, now)?;
        Ok(Some(job_id))
    }

    pub fn broadcast_prepared<R: AleoRpc>(
        &mut self,
        job_id: Digest,
        rpc: &mut R,
        now: u64,
    ) -> Result<()> {
        let transaction = self.prepared_transaction(job_id)?;
        match rpc.broadcast_exact(&transaction) {
            Ok(()) => {
                self.record_broadcast_attempt(job_id, None, now)?;
                let status = self
                    .snapshot
                    .finality
                    .job(job_id)
                    .ok_or(FinalityError::UnknownJob)?
                    .status;
                if status == aleo_finality::ProofStatus::Prepared {
                    self.record_submitted(job_id, now)?;
                }
                Ok(())
            }
            Err(error) => {
                self.record_broadcast_attempt(job_id, Some(error.clone()), now)?;
                Err(RepositoryError::Adapter(error))
            }
        }
    }

    pub fn reconcile_submitted<R: AleoRpc>(
        &mut self,
        job_id: Digest,
        rpc: &mut R,
        now: u64,
    ) -> Result<Option<ReconcileOutcome>> {
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?
            .clone();
        if job.status != aleo_finality::ProofStatus::Submitted {
            return Err(RepositoryError::Corruption(
                "only a Submitted job can be reconciled".into(),
            ));
        }
        let transaction_id = job.aleo_transaction_id.ok_or_else(|| {
            RepositoryError::Corruption("Submitted job has no transaction ID".into())
        })?;
        let observation = rpc
            .finalized_observation(&transaction_id, job.pre_head.table_id)
            .map_err(RepositoryError::Adapter)?;
        let Some((height, head)) = observation else {
            return Ok(None);
        };
        self.reconcile_finalized(job_id, &transaction_id, height, head, now)
            .map(Some)
    }

    pub fn admit(&mut self, job: ProofJob, payload: &[u8]) -> Result<()> {
        validate_len(payload, MAX_PAYLOAD_BYTES, "proving payload")?;
        let digest = payload_digest(payload);
        if digest != job.proving_payload_digest {
            return Err(RepositoryError::Corruption(
                "payload digest differs from proof job".into(),
            ));
        }
        self.store_sidecar(SidecarKind::Payload, digest, payload)?;
        let mut candidate = self.snapshot.clone();
        candidate.finality.admit(job)?;
        self.commit(candidate)
    }

    pub fn admit_typed(&mut self, job: ProofJob, payload: &ProvingPayload) -> Result<()> {
        payload.validate_job(&job)?;
        if payload.relation.confirmed_operation().is_some() {
            return Err(RepositoryError::Corruption(
                "confirmed-only relation requires admit_confirmed_typed".into(),
            ));
        }
        let bytes = payload.encode()?;
        self.admit(job, &bytes)
    }

    /// Admit a terminal or otherwise destructive relation only from an exact,
    /// fully drained Aleo-confirmed head. Admission itself opens the next
    /// bounded job, so the barrier must be checked before mutating finality.
    pub fn admit_confirmed_typed(
        &mut self,
        job: ProofJob,
        payload: &ProvingPayload,
        observed_head: AleoTableHead,
        observed_finalized_height: u32,
    ) -> Result<()> {
        payload.validate_job(&job)?;
        let operation = payload.relation.confirmed_operation().ok_or_else(|| {
            RepositoryError::Corruption(
                "ordinary relation must use bounded asynchronous admit_typed".into(),
            )
        })?;
        let authorization = self.snapshot.finality.authorize_confirmed_operation(
            operation,
            job.pre_head.table_id,
            observed_head,
            observed_finalized_height,
        )?;
        if authorization.barrier.head.logical != job.pre_head {
            return Err(RepositoryError::Corruption(
                "confirmed relation pre-head differs from the exact Aleo barrier".into(),
            ));
        }
        let bytes = payload.encode()?;
        self.admit(job, &bytes)
    }

    pub fn claim_for_proving(&mut self, job_id: Digest, now: u64) -> Result<Vec<u8>> {
        let digest = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?
            .proving_payload_digest;
        let payload = self.load_checked(SidecarKind::Payload, digest, MAX_PAYLOAD_BYTES)?;
        let mut candidate = self.snapshot.clone();
        candidate.finality.claim_for_proving(job_id, now)?;
        self.commit(candidate)?;
        Ok(payload)
    }

    pub fn claim_typed_for_proving(&mut self, job_id: Digest, now: u64) -> Result<ProvingPayload> {
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?
            .clone();
        let bytes = self.load_checked(
            SidecarKind::Payload,
            job.proving_payload_digest,
            MAX_PAYLOAD_BYTES,
        )?;
        let payload = ProvingPayload::decode(&bytes)?;
        payload.validate_job(&job)?;
        let mut candidate = self.snapshot.clone();
        candidate.finality.claim_for_proving(job_id, now)?;
        self.commit(candidate)?;
        Ok(payload)
    }

    pub fn claim_for_worker(
        &mut self,
        binding: WorkerBinding,
        job_id: Digest,
        now: u64,
    ) -> Result<ProvingPayload> {
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?
            .clone();
        let bytes = self.load_checked(
            SidecarKind::Payload,
            job.proving_payload_digest,
            MAX_PAYLOAD_BYTES,
        )?;
        let payload = ProvingPayload::decode(&bytes)?;
        payload.validate_job(&job)?;
        if !binding.matches_payload(&payload) {
            return Err(RepositoryError::Corruption(
                "relation worker binding differs from typed proving payload".into(),
            ));
        }
        let mut candidate = self.snapshot.clone();
        candidate.finality.claim_for_proving(job_id, now)?;
        self.commit(candidate)?;
        Ok(payload)
    }

    pub fn next_typed_for_worker(
        &self,
        relation: RelationKind,
        parent_circuit_id: Digest,
        parent_manifest_digest: Digest,
        overlay: Option<(Digest, Digest)>,
        now: u64,
        retry_base_seconds: u64,
        retry_max_seconds: u64,
    ) -> Option<Digest> {
        if relation.overlay_public_input_count().is_some() != overlay.is_some() {
            return None;
        }
        let (overlay_circuit_id, overlay_manifest_digest) = overlay
            .map(|(circuit, manifest)| (Some(circuit), Some(manifest)))
            .unwrap_or((None, None));
        self.snapshot.finality.next_provable_for_binding(
            parent_circuit_id,
            parent_manifest_digest,
            overlay_circuit_id,
            overlay_manifest_digest,
            now,
            retry_base_seconds,
            retry_max_seconds,
        )
    }

    pub fn next_for_worker(
        &self,
        binding: WorkerBinding,
        now: u64,
        retry_base_seconds: u64,
        retry_max_seconds: u64,
    ) -> Option<Digest> {
        self.next_typed_for_worker(
            binding.relation,
            binding.parent_circuit_id,
            binding.parent_manifest_digest,
            binding.overlay,
            now,
            retry_base_seconds,
            retry_max_seconds,
        )
    }

    pub fn typed_payload(&self, job_id: Digest) -> Result<ProvingPayload> {
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?;
        let bytes = self.load_checked(
            SidecarKind::Payload,
            job.proving_payload_digest,
            MAX_PAYLOAD_BYTES,
        )?;
        let payload = ProvingPayload::decode(&bytes)?;
        payload.validate_job(job)?;
        Ok(payload)
    }

    pub fn proved_artifact(&self, job_id: Digest) -> Result<Vec<u8>> {
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?;
        let digest = job
            .proof_digest
            .ok_or_else(|| RepositoryError::Corruption("proof digest is missing".into()))?;
        self.load_checked(SidecarKind::Proof, digest, MAX_PROOF_BYTES)
    }

    pub fn record_proved(&mut self, job_id: Digest, proof: &[u8], now: u64) -> Result<Digest> {
        validate_len(proof, MAX_PROOF_BYTES, "Varuna proof")?;
        let digest = proof_digest(proof);
        self.store_sidecar(SidecarKind::Proof, digest, proof)?;
        let mut candidate = self.snapshot.clone();
        candidate.finality.record_proved(job_id, digest, now)?;
        self.commit(candidate)?;
        Ok(digest)
    }

    /// Persist the exact signed transaction and Prepared outbox entry before
    /// any RPC broadcast. Retrying must reuse these exact bytes.
    pub fn prepare_submission(
        &mut self,
        job_id: Digest,
        transaction_id: String,
        transaction: &[u8],
        now: u64,
    ) -> Result<Digest> {
        if transaction_id.is_empty() {
            return Err(RepositoryError::Corruption(
                "transaction ID is empty".into(),
            ));
        }
        validate_len(transaction, MAX_TRANSACTION_BYTES, "signed transaction")?;
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?;
        if self
            .snapshot
            .finality
            .next_submittable(job.pre_head.table_id)
            .is_none_or(|next| next.job_id != job_id)
        {
            return Err(RepositoryError::Corruption(
                "submission preparation would skip the confirmed head".into(),
            ));
        }
        let digest = transaction_digest(transaction);
        if let Some(existing) = self.snapshot.outbox.get(&job_id) {
            if existing.transaction_id == transaction_id && existing.transaction_digest == digest {
                return Ok(digest);
            }
            return Err(RepositoryError::Corruption(
                "job already has a different prepared transaction".into(),
            ));
        }
        self.store_sidecar(SidecarKind::Transaction, digest, transaction)?;
        let mut candidate = self.snapshot.clone();
        candidate.outbox.insert(
            job_id,
            SubmissionOutboxEntry {
                job_id,
                transaction_id,
                transaction_digest: digest,
                prepared_at: now,
                updated_at: now,
                broadcast_attempts: 0,
                last_error: None,
            },
        );
        candidate.finality.record_prepared(job_id, now)?;
        self.commit(candidate)?;
        Ok(digest)
    }

    pub fn prepared_transaction(&self, job_id: Digest) -> Result<Vec<u8>> {
        let entry = self
            .snapshot
            .outbox
            .get(&job_id)
            .ok_or_else(|| RepositoryError::Corruption("outbox entry is missing".into()))?;
        self.load_checked(
            SidecarKind::Transaction,
            entry.transaction_digest,
            MAX_TRANSACTION_BYTES,
        )
    }

    pub fn record_broadcast_attempt(
        &mut self,
        job_id: Digest,
        error: Option<String>,
        now: u64,
    ) -> Result<()> {
        let mut candidate = self.snapshot.clone();
        let entry = candidate
            .outbox
            .get_mut(&job_id)
            .ok_or_else(|| RepositoryError::Corruption("outbox entry is missing".into()))?;
        entry.broadcast_attempts = entry
            .broadcast_attempts
            .checked_add(1)
            .ok_or_else(|| RepositoryError::Corruption("broadcast attempts overflow".into()))?;
        entry.updated_at = now;
        entry.last_error = error;
        self.commit(candidate)
    }

    pub fn record_submitted(&mut self, job_id: Digest, now: u64) -> Result<()> {
        let entry = self
            .snapshot
            .outbox
            .get(&job_id)
            .ok_or_else(|| RepositoryError::Corruption("outbox entry is missing".into()))?;
        self.load_checked(
            SidecarKind::Transaction,
            entry.transaction_digest,
            MAX_TRANSACTION_BYTES,
        )?;
        let transaction_id = entry.transaction_id.clone();
        let mut candidate = self.snapshot.clone();
        candidate
            .finality
            .record_submitted(job_id, transaction_id, now)?;
        self.commit(candidate)
    }

    pub fn reconcile_finalized(
        &mut self,
        job_id: Digest,
        observed_transaction_id: &str,
        finalized_block_height: u32,
        observed_head: AleoTableHead,
        now: u64,
    ) -> Result<ReconcileOutcome> {
        let mut candidate = self.snapshot.clone();
        let outcome = candidate.finality.reconcile_finalized(
            job_id,
            observed_transaction_id,
            finalized_block_height,
            observed_head,
            now,
        )?;
        self.commit(candidate)?;
        Ok(outcome)
    }

    pub fn record_retryable_failure(
        &mut self,
        job_id: Digest,
        error: String,
        now: u64,
    ) -> Result<()> {
        if self.snapshot.outbox.contains_key(&job_id) {
            return Err(RepositoryError::Corruption(
                "prepared transaction must be reconciled, never reproved".into(),
            ));
        }
        let mut candidate = self.snapshot.clone();
        candidate
            .finality
            .record_retryable_failure(job_id, error, now)?;
        self.commit(candidate)
    }

    pub fn record_permanent_failure(
        &mut self,
        job_id: Digest,
        error: String,
        now: u64,
    ) -> Result<()> {
        if self.snapshot.outbox.contains_key(&job_id) {
            return Err(RepositoryError::Corruption(
                "prepared transaction must be reconciled before failure classification".into(),
            ));
        }
        let mut candidate = self.snapshot.clone();
        candidate
            .finality
            .record_permanent_failure(job_id, error, now)?;
        self.commit(candidate)
    }

    fn commit(&mut self, candidate: Snapshot) -> Result<()> {
        let bytes = borsh::to_vec(&candidate)
            .map_err(|error| RepositoryError::Corruption(format!("encode snapshot: {error}")))?;
        write_atomic(&self.snapshot_path, &bytes)?;
        self.snapshot = candidate;
        Ok(())
    }

    fn persist(&self) -> Result<()> {
        let bytes = borsh::to_vec(&self.snapshot)
            .map_err(|error| RepositoryError::Corruption(format!("encode snapshot: {error}")))?;
        write_atomic(&self.snapshot_path, &bytes)
    }

    fn store_sidecar(&self, kind: SidecarKind, digest: Digest, bytes: &[u8]) -> Result<()> {
        let path = self.sidecar_path(kind, digest);
        if path.exists() {
            let existing = fs::read(&path)?;
            if existing != bytes {
                return Err(RepositoryError::Corruption(
                    "digest-keyed sidecar contains different bytes".into(),
                ));
            }
            return Ok(());
        }
        write_atomic(&path, bytes)
    }

    fn load_checked(&self, kind: SidecarKind, digest: Digest, max: usize) -> Result<Vec<u8>> {
        let bytes = fs::read(self.sidecar_path(kind, digest))?;
        validate_len(&bytes, max, "sidecar")?;
        if kind.digest(&bytes) != digest {
            return Err(RepositoryError::Corruption(
                "sidecar digest mismatch".into(),
            ));
        }
        Ok(bytes)
    }

    fn sidecar_path(&self, kind: SidecarKind, digest: Digest) -> PathBuf {
        self.root
            .join(kind.directory())
            .join(format!("{}.bin", hex_digest(digest)))
    }
}

#[derive(Clone, Copy)]
enum SidecarKind {
    Payload,
    Proof,
    Transaction,
}

impl SidecarKind {
    fn directory(self) -> &'static str {
        match self {
            Self::Payload => "payloads",
            Self::Proof => "proofs",
            Self::Transaction => "transactions",
        }
    }

    fn digest(self, bytes: &[u8]) -> Digest {
        match self {
            Self::Payload => payload_digest(bytes),
            Self::Proof => proof_digest(bytes),
            Self::Transaction => transaction_digest(bytes),
        }
    }
}

fn domain_digest(domain: &[u8], bytes: &[u8]) -> Digest {
    let mut hasher = Blake2b512::new();
    hasher.update(domain);
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    let output = hasher.finalize();
    output[..32].try_into().expect("Blake2b output is 64 bytes")
}

pub fn payload_digest(bytes: &[u8]) -> Digest {
    domain_digest(b"zgame.aleo.async.payload.v1", bytes)
}

pub fn proof_digest(bytes: &[u8]) -> Digest {
    domain_digest(b"zgame.aleo.async.proof.v1", bytes)
}

pub fn transaction_digest(bytes: &[u8]) -> Digest {
    domain_digest(b"zgame.aleo.async.transaction.v1", bytes)
}

fn validate_len(bytes: &[u8], max: usize, name: &str) -> Result<()> {
    if bytes.is_empty() || bytes.len() > max {
        return Err(RepositoryError::Corruption(format!(
            "{name} length is outside 1..={max}"
        )));
    }
    Ok(())
}

fn hex_digest(digest: Digest) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(64);
    for byte in digest {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0x0f) as usize] as char);
    }
    text
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| RepositoryError::Corruption("path has no parent".into()))?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("snapshot"),
        std::process::id()
    ));
    let mut file = fs::File::create(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aleo_finality::{ExpectedAleoHead, LogicalHead, ProofStatus};

    fn d(value: u8) -> Digest {
        [value; 32]
    }

    fn logical(seq: u32, value: u8) -> LogicalHead {
        LogicalHead {
            table_id: d(1),
            hand_id: 9,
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

    fn job(id: u8, pre: LogicalHead, post: LogicalHead, payload: &[u8]) -> ProofJob {
        let circuit_id = d(id + 20);
        let manifest_digest = d(id + 30);
        ProofJob {
            job_id: d(id),
            circuit_id,
            manifest_digest,
            overlay_circuit_id: None,
            overlay_manifest_digest: None,
            proving_payload_digest: payload_digest(payload),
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
            accepted_at: 100,
            updated_at: 100,
            proof_digest: None,
            aleo_transaction_id: None,
            finalized_block_height: None,
            error: None,
        }
    }

    fn typed_payload(
        relation: RelationKind,
        pre: LogicalHead,
        post: LogicalHead,
        circuit_id: Digest,
        manifest_digest: Digest,
        overlay: Option<(Digest, Digest)>,
    ) -> ProvingPayload {
        ProvingPayload::new(
            relation,
            RelationBinding {
                circuit_id,
                manifest_digest,
                public_input_count: relation.parent_public_input_count(),
            },
            overlay.map(|(circuit_id, manifest_digest)| RelationBinding {
                circuit_id,
                manifest_digest,
                public_input_count: relation.overlay_public_input_count().unwrap(),
            }),
            pre,
            post,
            1,
            b"aleo-varuna witness codec".to_vec(),
        )
        .unwrap()
    }

    fn temp_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "zgame_aleo_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn sidecars_outbox_restart_and_exact_reconciliation_are_durable() {
        let root = temp_root("durable");
        let payload = b"typed incremental relation payload";
        let proof = b"varuna proof";
        let transaction = b"exact deterministic signed Aleo transaction";
        let h0 = confirmed(20, 2, 90);
        let transition = job(1, h0.logical, logical(21, 6), payload);
        let expected = transition.expected_aleo_head.finalized_at(200).unwrap();

        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        repository.admit(transition, payload).unwrap();
        assert_eq!(repository.claim_for_proving(d(1), 101).unwrap(), payload);
        drop(repository);

        let mut repository = Repository::open(&root).unwrap();
        assert_eq!(
            repository.finality().job(d(1)).unwrap().status,
            ProofStatus::Accepted
        );
        repository.claim_for_proving(d(1), 102).unwrap();
        repository.record_proved(d(1), proof, 103).unwrap();
        let transaction_hash = repository
            .prepare_submission(d(1), "at1transition21".into(), transaction, 104)
            .unwrap();
        drop(repository);

        let mut repository = Repository::open(&root).unwrap();
        assert_eq!(repository.prepared_transaction(d(1)).unwrap(), transaction);
        assert_eq!(
            repository.outbox(d(1)).unwrap().transaction_digest,
            transaction_hash
        );
        repository
            .record_broadcast_attempt(d(1), None, 105)
            .unwrap();
        repository.record_submitted(d(1), 106).unwrap();
        assert_eq!(
            repository
                .reconcile_finalized(d(1), "at1transition21", 200, expected, 107)
                .unwrap(),
            ReconcileOutcome::Finalized
        );
        assert!(
            repository
                .finality()
                .confirmed_barrier(d(1), expected)
                .is_ok()
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn digest_domains_are_distinct() {
        let bytes = b"same bytes";
        assert_ne!(payload_digest(bytes), proof_digest(bytes));
        assert_ne!(payload_digest(bytes), transaction_digest(bytes));
        assert_ne!(proof_digest(bytes), transaction_digest(bytes));
    }

    #[test]
    fn typed_round_payload_binds_both_relation_workers_before_claim() {
        let root = temp_root("typed_round");
        let h0 = confirmed(20, 2, 90);
        let pre = h0.logical;
        let post = logical(21, 6);
        let parent_circuit = d(21);
        let parent_manifest = d(31);
        let overlay_circuit = d(51);
        let overlay_manifest = d(61);
        let payload = typed_payload(
            RelationKind::CheckRoundAdvance,
            pre,
            post,
            parent_circuit,
            parent_manifest,
            Some((overlay_circuit, overlay_manifest)),
        );
        let bytes = payload.encode().unwrap();
        let mut transition = job(1, pre, post, &bytes);
        transition.overlay_circuit_id = Some(overlay_circuit);
        transition.overlay_manifest_digest = Some(overlay_manifest);

        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        repository.admit_typed(transition, &payload).unwrap();
        assert_eq!(
            repository.next_typed_for_worker(
                RelationKind::CheckRoundAdvance,
                parent_circuit,
                parent_manifest,
                Some((overlay_circuit, overlay_manifest)),
                101,
                1,
                30,
            ),
            Some(d(1))
        );
        assert_eq!(
            repository.claim_typed_for_proving(d(1), 102).unwrap(),
            payload
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn typed_payload_rejects_wrong_abi_and_parent_child_shape() {
        let pre = logical(20, 2);
        let post = logical(21, 6);
        let bad_count = ProvingPayload::new(
            RelationKind::CheckContinue,
            RelationBinding {
                circuit_id: d(21),
                manifest_digest: d(31),
                public_input_count: 25,
            },
            None,
            pre,
            post,
            1,
            vec![1],
        );
        assert!(bad_count.is_err());

        let missing_child = ProvingPayload::new(
            RelationKind::CheckRoundAdvance,
            RelationBinding {
                circuit_id: d(21),
                manifest_digest: d(31),
                public_input_count: 25,
            },
            None,
            pre,
            post,
            1,
            vec![1],
        );
        assert!(missing_child.is_err());
    }

    #[test]
    fn terminal_typed_admission_requires_exact_confirmed_barrier() {
        let root = temp_root("terminal_barrier");
        let h0 = confirmed(20, 2, 90);
        let pre = h0.logical;
        let post = logical(21, 6);
        let payload = typed_payload(
            RelationKind::FoldUncontestedTerminal,
            pre,
            post,
            d(21),
            d(31),
            None,
        );
        let bytes = payload.encode().unwrap();

        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        assert!(
            repository
                .admit_typed(job(1, pre, post, &bytes), &payload)
                .is_err()
        );

        let mut wrong = h0;
        wrong.deadline_height += 1;
        assert!(
            repository
                .admit_confirmed_typed(job(1, pre, post, &bytes), &payload, wrong, 101)
                .is_err()
        );
        repository
            .admit_confirmed_typed(job(1, pre, post, &bytes), &payload, h0, 101)
            .unwrap();
        assert_eq!(
            repository
                .finality()
                .table_status(d(1))
                .unwrap()
                .finality_lag,
            1
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn timeout_typed_admission_requires_authenticated_expired_height() {
        let root = temp_root("timeout_height");
        let h0 = confirmed(20, 2, 90);
        let pre = h0.logical;
        let post = logical(21, 6);
        let payload = typed_payload(
            RelationKind::BettingTimeoutContinue,
            pre,
            post,
            d(21),
            d(31),
            None,
        );
        let bytes = payload.encode().unwrap();

        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        assert!(
            repository
                .admit_confirmed_typed(job(1, pre, post, &bytes), &payload, h0, 100)
                .is_err()
        );
        repository
            .admit_confirmed_typed(job(1, pre, post, &bytes), &payload, h0, 101)
            .unwrap();

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn next_hand_typed_payload_requires_confirmed_cross_hand_progression() {
        let root = temp_root("next_hand");
        let h0 = confirmed(20, 2, 90);
        let pre = h0.logical;
        let mut post = logical(0, 6);
        post.hand_id = pre.hand_id + 1;
        let payload = typed_payload(RelationKind::NextHand, pre, post, d(21), d(31), None);
        let bytes = payload.encode().unwrap();
        let mut transition = job(1, pre, post, &bytes);
        transition.expected_aleo_head.logical = post;

        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        assert!(
            repository
                .admit_typed(transition.clone(), &payload)
                .is_err()
        );
        repository
            .admit_confirmed_typed(transition, &payload, h0, 101)
            .unwrap();

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn showdown_terminal_is_confirmed_only_and_same_hand() {
        let root = temp_root("showdown_terminal");
        let h0 = confirmed(20, 2, 90);
        let pre = h0.logical;
        let post = logical(21, 6);
        let payload = typed_payload(
            RelationKind::ShowdownTerminal,
            pre,
            post,
            d(21),
            d(31),
            None,
        );
        let bytes = payload.encode().unwrap();
        let transition = job(1, pre, post, &bytes);
        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        assert!(
            repository
                .admit_typed(transition.clone(), &payload)
                .is_err()
        );
        repository
            .admit_confirmed_typed(transition, &payload, h0, 101)
            .unwrap();
        let _ = fs::remove_dir_all(root);
    }

    struct FakeProver {
        binding: WorkerBinding,
        proof: Vec<u8>,
    }

    impl RelationProver for FakeProver {
        fn binding(&self) -> WorkerBinding {
            self.binding
        }

        fn prove(
            &mut self,
            _payload: &ProvingPayload,
        ) -> std::result::Result<Vec<u8>, ProvingFailure> {
            Ok(self.proof.clone())
        }
    }

    struct FakeBuilder;

    impl AleoTransactionBuilder for FakeBuilder {
        fn build_signed(
            &mut self,
            job: &ProofJob,
            payload: &ProvingPayload,
            proof: &[u8],
        ) -> std::result::Result<SignedTransaction, String> {
            if payload.pre_head != job.pre_head || proof != b"typed varuna proof" {
                return Err("builder received a spliced artifact".into());
            }
            Ok(SignedTransaction {
                transaction_id: "at1typedtransition".into(),
                bytes: b"exact typed signed transaction".to_vec(),
            })
        }
    }

    struct FakeRpc {
        expected_transaction: Vec<u8>,
        observation: Option<(u32, AleoTableHead)>,
        broadcasts: u32,
    }

    impl AleoRpc for FakeRpc {
        fn broadcast_exact(&mut self, transaction: &[u8]) -> std::result::Result<(), String> {
            if transaction != self.expected_transaction {
                return Err("transaction bytes changed across retry".into());
            }
            self.broadcasts += 1;
            Ok(())
        }

        fn finalized_observation(
            &mut self,
            transaction_id: &str,
            _table_id: Digest,
        ) -> std::result::Result<Option<(u32, AleoTableHead)>, String> {
            if transaction_id != "at1typedtransition" {
                return Err("wrong transaction ID".into());
            }
            Ok(self.observation)
        }
    }

    #[test]
    fn adapter_pipeline_proves_prepares_broadcasts_and_reconciles_exactly() {
        let root = temp_root("adapter_pipeline");
        let h0 = confirmed(20, 2, 90);
        let pre = h0.logical;
        let post = logical(21, 6);
        let parent_circuit = d(21);
        let parent_manifest = d(31);
        let payload = typed_payload(
            RelationKind::CheckContinue,
            pre,
            post,
            parent_circuit,
            parent_manifest,
            None,
        );
        let bytes = payload.encode().unwrap();
        let transition = job(1, pre, post, &bytes);
        let expected = transition.expected_aleo_head.finalized_at(200).unwrap();
        let binding = WorkerBinding {
            relation: RelationKind::CheckContinue,
            parent_circuit_id: parent_circuit,
            parent_manifest_digest: parent_manifest,
            overlay: None,
        };

        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        repository.admit_typed(transition, &payload).unwrap();
        let mut prover = FakeProver {
            binding,
            proof: b"typed varuna proof".to_vec(),
        };
        assert_eq!(
            repository.run_prover_once(&mut prover, 101, 1, 30).unwrap(),
            Some(d(1))
        );
        assert_eq!(
            repository
                .prepare_next_submission(d(1), &mut FakeBuilder, 102)
                .unwrap(),
            Some(d(1))
        );
        let exact = b"exact typed signed transaction".to_vec();
        let mut rpc = FakeRpc {
            expected_transaction: exact,
            observation: Some((200, expected)),
            broadcasts: 0,
        };
        repository.broadcast_prepared(d(1), &mut rpc, 103).unwrap();
        assert_eq!(rpc.broadcasts, 1);
        assert_eq!(
            repository.reconcile_submitted(d(1), &mut rpc, 104).unwrap(),
            Some(ReconcileOutcome::Finalized)
        );
        assert!(
            repository
                .finality()
                .confirmed_barrier(d(1), expected)
                .is_ok()
        );

        let _ = fs::remove_dir_all(root);
    }
}
