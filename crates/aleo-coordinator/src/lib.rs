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
    AleoTableHead, ConfirmedOperation, DEFAULT_PROVING_LEASE_SECONDS, Digest, FinalityError,
    FinalityState, HeadProgression, ProofJob, ProvingFence, ProvingLease, ReconcileOutcome,
};
use blake2::{Blake2b512, Digest as BlakeDigest};
use borsh::{BorshDeserialize, BorshSerialize};
use thiserror::Error;

const SCHEMA_VERSION: u32 = 3;
const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
const MAX_PROOF_BYTES: usize = 4 * 1024 * 1024;
const MAX_TRANSACTION_BYTES: usize = 4 * 1024 * 1024;
const MAX_TENTATIVE_STATE_BYTES: usize = 16 * 1024 * 1024;
const PROVING_PAYLOAD_SCHEMA_VERSION: u16 = 2;
const TENTATIVE_STATE_SCHEMA_VERSION: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, BorshSerialize, BorshDeserialize)]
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
    ShowdownReady,
    ShowdownReadyRit,
    ShowdownTerminalRit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
#[borsh(use_discriminant = true)]
pub enum EffectKind {
    Continue = 1,
    RoundAdvance = 2,
    Terminal = 3,
    NextHand = 4,
    ShowdownReady = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
#[borsh(use_discriminant = true)]
pub enum AuthorityPolicy {
    ActorSigner = 1,
    TableOperator = 2,
    Permissionless = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum FinalityPolicy {
    BoundedAsync,
    ConfirmedOnly(ConfirmedOperation),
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
            Self::ShowdownTerminal | Self::ShowdownTerminalRit => 28,
            Self::ShowdownReady => 24,
            Self::ShowdownReadyRit => 24,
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
            Self::ShowdownTerminal | Self::ShowdownTerminalRit => {
                Some(ConfirmedOperation::TerminalSettlement)
            }
            Self::NextHand => Some(ConfirmedOperation::NextHand),
            Self::ShowdownReady => None,
            Self::ShowdownReadyRit => None,
            _ => None,
        }
    }

    pub const fn effect_kind(self) -> EffectKind {
        match self {
            Self::CheckContinue
            | Self::CallContinue
            | Self::RaiseContinue
            | Self::BetContinue
            | Self::FoldContinue
            | Self::BettingTimeoutContinue => EffectKind::Continue,
            Self::CheckRoundAdvance => EffectKind::RoundAdvance,
            Self::FoldUncontestedTerminal
            | Self::BettingTimeoutTerminal
            | Self::ShowdownTerminal
            | Self::ShowdownTerminalRit => EffectKind::Terminal,
            Self::NextHand => EffectKind::NextHand,
            Self::ShowdownReady | Self::ShowdownReadyRit => EffectKind::ShowdownReady,
        }
    }

    pub const fn authority_policy(self) -> AuthorityPolicy {
        match self {
            Self::BettingTimeoutContinue
            | Self::BettingTimeoutTerminal
            | Self::ShowdownTerminal
            | Self::ShowdownTerminalRit => AuthorityPolicy::Permissionless,
            Self::NextHand => AuthorityPolicy::TableOperator,
            _ => AuthorityPolicy::ActorSigner,
        }
    }

    pub const fn finality_policy(self) -> FinalityPolicy {
        match self.confirmed_operation() {
            Some(operation) => FinalityPolicy::ConfirmedOnly(operation),
            None => FinalityPolicy::BoundedAsync,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedRelationDeployment {
    pub relation: RelationKind,
    pub parent: RelationBinding,
    pub overlay: Option<RelationBinding>,
    pub leo_program: String,
    pub leo_function: String,
    pub effect_kind: EffectKind,
    pub authority_policy: AuthorityPolicy,
    pub finality_policy: FinalityPolicy,
    pub artifact_digest: Digest,
}

impl AuthenticatedRelationDeployment {
    pub fn validate(&self) -> Result<()> {
        self.parent.validate()?;
        if self.parent.public_input_count != self.relation.parent_public_input_count()
            || self
                .overlay
                .as_ref()
                .map(|binding| binding.public_input_count)
                != self.relation.overlay_public_input_count()
            || self
                .overlay
                .as_ref()
                .is_some_and(|binding| binding.manifest_digest != self.parent.manifest_digest)
            || self.leo_program.is_empty()
            || self.leo_function.is_empty()
            || self.effect_kind != self.relation.effect_kind()
            || self.authority_policy != self.relation.authority_policy()
            || self.artifact_digest == [0; 32]
            || self.finality_policy != self.relation.finality_policy()
        {
            return Err(RepositoryError::Corruption(
                "authenticated relation deployment is not canonical".into(),
            ));
        }
        if let Some(overlay) = &self.overlay {
            overlay.validate()?;
        }
        Ok(())
    }

    pub fn worker_binding(&self) -> WorkerBinding {
        WorkerBinding {
            relation: self.relation,
            parent_circuit_id: self.parent.circuit_id,
            parent_manifest_digest: self.parent.manifest_digest,
            overlay: self
                .overlay
                .as_ref()
                .map(|binding| (binding.circuit_id, binding.manifest_digest)),
        }
    }

    fn validate_payload(&self, payload: &ProvingPayload) -> Result<()> {
        self.validate()?;
        if payload.relation != self.relation
            || payload.parent != self.parent
            || payload.overlay != self.overlay
        {
            return Err(RepositoryError::Corruption(
                "typed proving payload differs from authenticated deployment manifest".into(),
            ));
        }
        Ok(())
    }
}

pub trait DeploymentRegistry {
    fn relation(
        &self,
        relation: RelationKind,
    ) -> std::result::Result<AuthenticatedRelationDeployment, String>;
}

fn authenticated_deployment<R: DeploymentRegistry>(
    registry: &R,
    payload: &ProvingPayload,
) -> Result<AuthenticatedRelationDeployment> {
    let deployment = registry
        .relation(payload.relation)
        .map_err(RepositoryError::Adapter)?;
    deployment.validate_payload(payload)?;
    Ok(deployment)
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct RelationBinding {
    pub circuit_id: Digest,
    pub manifest_digest: Digest,
    pub public_input_count: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct LeoPublicStatement {
    /// Exact little-endian canonical field encodings, including the leading
    /// Leo `1field` verifier convention.
    pub fields: Vec<Digest>,
}

impl LeoPublicStatement {
    pub fn validate(&self, binding: &RelationBinding) -> Result<()> {
        if self.fields.len() != usize::from(binding.public_input_count) + 1
            || self.fields.first().copied() != Some(one_field_digest())
            || self.fields.get(2).copied() != Some(binding.circuit_id)
            || self.fields.get(3).copied() != Some(binding.manifest_digest)
            || self.fields.iter().any(|field| field == &[0xff; 32])
        {
            return Err(RepositoryError::Corruption(
                "Leo public statement differs from its authenticated relation binding".into(),
            ));
        }
        Ok(())
    }
}

fn one_field_digest() -> Digest {
    let mut one = [0u8; 32];
    one[0] = 1;
    one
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
    pub parent_statement: LeoPublicStatement,
    pub overlay_statement: Option<LeoPublicStatement>,
    pub pre_head: aleo_finality::LogicalHead,
    pub post_head: aleo_finality::LogicalHead,
    pub witness_codec: u16,
    pub witness: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedProvingPayload {
    pub payload: ProvingPayload,
    pub lease: ProvingLease,
}

/// Durable adapter-owned poker state material for one tentative head. The
/// coordinator does not interpret the codec payload, but it authenticates the
/// complete incremental head that the payload claims to represent.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TentativeStateArtifact {
    pub schema_version: u16,
    pub codec: u16,
    pub head: aleo_finality::LogicalHead,
    pub bytes: Vec<u8>,
}

impl TentativeStateArtifact {
    pub fn new(codec: u16, head: aleo_finality::LogicalHead, bytes: Vec<u8>) -> Result<Self> {
        let artifact = Self {
            schema_version: TENTATIVE_STATE_SCHEMA_VERSION,
            codec,
            head,
            bytes,
        };
        artifact.validate()?;
        Ok(artifact)
    }

    fn validate(&self) -> Result<()> {
        if self.schema_version != TENTATIVE_STATE_SCHEMA_VERSION
            || self.codec == 0
            || self.bytes.is_empty()
        {
            return Err(RepositoryError::Corruption(
                "tentative state artifact is not canonical".into(),
            ));
        }
        self.head.validate()?;
        validate_len(
            &self.bytes,
            MAX_TENTATIVE_STATE_BYTES,
            "tentative poker state",
        )
    }

    fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let bytes = borsh::to_vec(self).map_err(|error| {
            RepositoryError::Corruption(format!("encode tentative state: {error}"))
        })?;
        validate_len(
            &bytes,
            MAX_TENTATIVE_STATE_BYTES,
            "encoded tentative poker state",
        )?;
        Ok(bytes)
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        validate_len(
            bytes,
            MAX_TENTATIVE_STATE_BYTES,
            "encoded tentative poker state",
        )?;
        let artifact = Self::try_from_slice(bytes).map_err(|error| {
            RepositoryError::Corruption(format!("decode tentative state: {error}"))
        })?;
        artifact.validate()?;
        Ok(artifact)
    }
}

impl ProvingPayload {
    pub fn new(
        relation: RelationKind,
        parent: RelationBinding,
        overlay: Option<RelationBinding>,
        parent_statement: LeoPublicStatement,
        overlay_statement: Option<LeoPublicStatement>,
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
            parent_statement,
            overlay_statement,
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
        self.parent_statement.validate(&self.parent)?;
        self.pre_head.validate()?;
        self.post_head.validate()?;
        if self.parent.public_input_count != self.relation.parent_public_input_count()
            || self
                .overlay
                .as_ref()
                .map(|binding| binding.public_input_count)
                != self.relation.overlay_public_input_count()
            || self.overlay.is_some() != self.overlay_statement.is_some()
            || self.witness_codec == 0
            || self.witness.is_empty()
            || self
                .overlay
                .as_ref()
                .is_some_and(|binding| binding.manifest_digest != self.parent.manifest_digest)
        {
            return Err(RepositoryError::Corruption(
                "typed proving payload shape is not canonical".into(),
            ));
        }
        if let Some(overlay) = &self.overlay {
            overlay.validate()?;
            self.overlay_statement
                .as_ref()
                .ok_or_else(|| {
                    RepositoryError::Corruption("overlay public statement is missing".into())
                })?
                .validate(overlay)?;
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
    tentative_states: BTreeMap<Digest, Digest>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            finality: FinalityState::default(),
            outbox: BTreeMap::new(),
            tentative_states: BTreeMap::new(),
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
        fs::create_dir_all(root.join("tentative-states"))?;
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

    pub fn tentative_state(&self, job_id: Digest) -> Result<TentativeStateArtifact> {
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?;
        let digest = self
            .snapshot
            .tentative_states
            .get(&job_id)
            .copied()
            .ok_or_else(|| {
                RepositoryError::Corruption("tentative state index is missing".into())
            })?;
        let bytes = self.load_checked(
            SidecarKind::TentativeState,
            digest,
            MAX_TENTATIVE_STATE_BYTES,
        )?;
        let artifact = TentativeStateArtifact::decode(&bytes)?;
        if artifact.head != job.post_head {
            return Err(RepositoryError::Corruption(
                "tentative state head differs from proof job post-head".into(),
            ));
        }
        Ok(artifact)
    }

    pub fn register_table(&mut self, head: AleoTableHead) -> Result<()> {
        let mut candidate = self.snapshot.clone();
        candidate.finality.register_table(head)?;
        self.commit(candidate)
    }

    pub fn expire_proving_leases(&mut self, now: u64) -> Result<Vec<Digest>> {
        let mut candidate = self.snapshot.clone();
        let expired = candidate.finality.expire_proving_leases(now)?;
        if !expired.is_empty() {
            self.commit(candidate)?;
        }
        Ok(expired)
    }

    pub fn renew_proving_lease(
        &mut self,
        job_id: Digest,
        fence: &ProvingFence,
        now: u64,
        lease_seconds: u64,
    ) -> Result<ProvingLease> {
        let mut candidate = self.snapshot.clone();
        let lease = candidate
            .finality
            .renew_proving_lease(job_id, fence, now, lease_seconds)?;
        self.commit(candidate)?;
        Ok(lease)
    }

    pub fn run_prover_once<P: RelationProver, R: DeploymentRegistry>(
        &mut self,
        prover: &mut P,
        registry: &R,
        now: u64,
        retry_base_seconds: u64,
        retry_max_seconds: u64,
    ) -> Result<Option<Digest>> {
        let binding = prover.binding();
        let deployment = registry
            .relation(binding.relation)
            .map_err(RepositoryError::Adapter)?;
        deployment.validate()?;
        if deployment.worker_binding() != binding {
            return Err(RepositoryError::Corruption(
                "relation worker differs from authenticated deployment manifest".into(),
            ));
        }
        let Some(job_id) =
            self.next_for_worker(binding, now, retry_base_seconds, retry_max_seconds)
        else {
            return Ok(None);
        };
        let claimed = self.claim_for_worker(binding, job_id, now)?;
        match prover.prove(&claimed.payload) {
            Ok(proof) => {
                self.record_proved(job_id, &claimed.lease.fence, &proof, now)?;
            }
            Err(ProvingFailure::Retryable(error)) => {
                self.record_retryable_failure(job_id, &claimed.lease.fence, error, now)?;
            }
            Err(ProvingFailure::Permanent(error)) => {
                self.record_permanent_failure(job_id, &claimed.lease.fence, error, now)?;
            }
        }
        Ok(Some(job_id))
    }

    pub fn prepare_next_submission<B: AleoTransactionBuilder, R: DeploymentRegistry>(
        &mut self,
        table_id: Digest,
        builder: &mut B,
        registry: &R,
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
        authenticated_deployment(registry, &payload)?;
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

    fn admit(
        &mut self,
        job: ProofJob,
        payload: &[u8],
        state: &TentativeStateArtifact,
    ) -> Result<()> {
        validate_len(payload, MAX_PAYLOAD_BYTES, "proving payload")?;
        let payload_hash = payload_digest(payload);
        if payload_hash != job.proving_payload_digest {
            return Err(RepositoryError::Corruption(
                "payload digest differs from proof job".into(),
            ));
        }
        state.validate()?;
        if state.head != job.post_head {
            return Err(RepositoryError::Corruption(
                "tentative state head differs from proof job post-head".into(),
            ));
        }
        let state_bytes = state.encode()?;
        let state_hash = tentative_state_digest(&state_bytes);
        self.store_sidecar(SidecarKind::Payload, payload_hash, payload)?;
        self.store_sidecar(SidecarKind::TentativeState, state_hash, &state_bytes)?;
        let mut candidate = self.snapshot.clone();
        candidate.finality.admit(job.clone())?;
        if candidate
            .tentative_states
            .insert(job.job_id, state_hash)
            .is_some()
        {
            return Err(RepositoryError::Corruption(
                "proof job already has tentative state".into(),
            ));
        }
        self.commit(candidate)
    }

    pub fn admit_typed<R: DeploymentRegistry>(
        &mut self,
        job: ProofJob,
        payload: &ProvingPayload,
        state: &TentativeStateArtifact,
        registry: &R,
    ) -> Result<()> {
        authenticated_deployment(registry, payload)?;
        payload.validate_job(&job)?;
        if payload.relation.confirmed_operation().is_some() {
            return Err(RepositoryError::Corruption(
                "confirmed-only relation requires admit_confirmed_typed".into(),
            ));
        }
        let bytes = payload.encode()?;
        self.admit(job, &bytes, state)
    }

    /// Admit a terminal or otherwise destructive relation only from an exact,
    /// fully drained Aleo-confirmed head. Admission itself opens the next
    /// bounded job, so the barrier must be checked before mutating finality.
    pub fn admit_confirmed_typed<R: DeploymentRegistry>(
        &mut self,
        job: ProofJob,
        payload: &ProvingPayload,
        state: &TentativeStateArtifact,
        registry: &R,
        observed_head: AleoTableHead,
        observed_finalized_height: u32,
    ) -> Result<()> {
        authenticated_deployment(registry, payload)?;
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
        self.admit(job, &bytes, state)
    }

    pub fn claim_for_proving(
        &mut self,
        job_id: Digest,
        token: Digest,
        now: u64,
        lease_seconds: u64,
    ) -> Result<(Vec<u8>, ProvingLease)> {
        let digest = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?
            .proving_payload_digest;
        let payload = self.load_checked(SidecarKind::Payload, digest, MAX_PAYLOAD_BYTES)?;
        let mut candidate = self.snapshot.clone();
        let lease = candidate
            .finality
            .claim_for_proving(job_id, token, now, lease_seconds)?;
        self.commit(candidate)?;
        Ok((payload, lease))
    }

    pub fn claim_typed_for_proving(
        &mut self,
        job_id: Digest,
        token: Digest,
        now: u64,
        lease_seconds: u64,
    ) -> Result<ClaimedProvingPayload> {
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
        let lease = candidate
            .finality
            .claim_for_proving(job_id, token, now, lease_seconds)?;
        self.commit(candidate)?;
        Ok(ClaimedProvingPayload { payload, lease })
    }

    pub fn claim_for_worker(
        &mut self,
        binding: WorkerBinding,
        job_id: Digest,
        now: u64,
    ) -> Result<ClaimedProvingPayload> {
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
        let token = proving_fence_token(job_id, job.attempts + 1, now, binding);
        let lease = candidate.finality.claim_for_proving(
            job_id,
            token,
            now,
            DEFAULT_PROVING_LEASE_SECONDS,
        )?;
        self.commit(candidate)?;
        Ok(ClaimedProvingPayload { payload, lease })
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

    pub fn record_proved(
        &mut self,
        job_id: Digest,
        fence: &ProvingFence,
        proof: &[u8],
        now: u64,
    ) -> Result<Digest> {
        validate_len(proof, MAX_PROOF_BYTES, "Varuna proof")?;
        let digest = proof_digest(proof);
        self.store_sidecar(SidecarKind::Proof, digest, proof)?;
        let mut candidate = self.snapshot.clone();
        candidate
            .finality
            .record_proved(job_id, fence, digest, now)?;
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
        fence: &ProvingFence,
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
            .record_retryable_failure(job_id, fence, error, now)?;
        self.commit(candidate)
    }

    pub fn record_permanent_failure(
        &mut self,
        job_id: Digest,
        fence: &ProvingFence,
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
            .record_permanent_failure(job_id, fence, error, now)?;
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
    TentativeState,
}

impl SidecarKind {
    fn directory(self) -> &'static str {
        match self {
            Self::Payload => "payloads",
            Self::Proof => "proofs",
            Self::Transaction => "transactions",
            Self::TentativeState => "tentative-states",
        }
    }

    fn digest(self, bytes: &[u8]) -> Digest {
        match self {
            Self::Payload => payload_digest(bytes),
            Self::Proof => proof_digest(bytes),
            Self::Transaction => transaction_digest(bytes),
            Self::TentativeState => tentative_state_digest(bytes),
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

fn proving_fence_token(job_id: Digest, attempt: u32, now: u64, binding: WorkerBinding) -> Digest {
    let mut bytes = Vec::with_capacity(32 * 5 + 24);
    bytes.extend_from_slice(&job_id);
    bytes.extend_from_slice(&attempt.to_le_bytes());
    bytes.extend_from_slice(&now.to_le_bytes());
    bytes.extend_from_slice(&(binding.relation as u32).to_le_bytes());
    bytes.extend_from_slice(&binding.parent_circuit_id);
    bytes.extend_from_slice(&binding.parent_manifest_digest);
    if let Some((circuit, manifest)) = binding.overlay {
        bytes.extend_from_slice(&circuit);
        bytes.extend_from_slice(&manifest);
    }
    domain_digest(b"zgame.aleo.proving-fence.v1", &bytes)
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

pub fn tentative_state_digest(bytes: &[u8]) -> Digest {
    domain_digest(b"zgame.aleo.async.tentative-state.v1", bytes)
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

    #[derive(Debug, Clone)]
    struct TestRegistry(AuthenticatedRelationDeployment);

    impl DeploymentRegistry for TestRegistry {
        fn relation(
            &self,
            relation: RelationKind,
        ) -> std::result::Result<AuthenticatedRelationDeployment, String> {
            if self.0.relation != relation {
                return Err("unknown test relation".into());
            }
            Ok(self.0.clone())
        }
    }

    fn registry(payload: &ProvingPayload) -> TestRegistry {
        TestRegistry(AuthenticatedRelationDeployment {
            relation: payload.relation,
            parent: payload.parent.clone(),
            overlay: payload.overlay.clone(),
            leo_program: "zgame_poker_betting_v1.aleo".into(),
            leo_function: "test_relation".into(),
            effect_kind: payload.relation.effect_kind(),
            authority_policy: payload.relation.authority_policy(),
            finality_policy: payload.relation.finality_policy(),
            artifact_digest: d(90),
        })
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
            proving_lease: None,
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
        let parent = RelationBinding {
            circuit_id,
            manifest_digest,
            public_input_count: relation.parent_public_input_count(),
        };
        let overlay = overlay.map(|(circuit_id, manifest_digest)| RelationBinding {
            circuit_id,
            manifest_digest,
            public_input_count: relation.overlay_public_input_count().unwrap(),
        });
        ProvingPayload::new(
            relation,
            parent.clone(),
            overlay.clone(),
            statement(&parent),
            overlay.as_ref().map(statement),
            pre,
            post,
            1,
            b"aleo-varuna witness codec".to_vec(),
        )
        .unwrap()
    }

    fn statement(binding: &RelationBinding) -> LeoPublicStatement {
        let mut fields = vec![[0; 32]; usize::from(binding.public_input_count) + 1];
        fields[0] = one_field_digest();
        fields[1] = one_field_digest();
        fields[2] = binding.circuit_id;
        fields[3] = binding.manifest_digest;
        LeoPublicStatement { fields }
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

    fn tentative_state(head: LogicalHead) -> TentativeStateArtifact {
        TentativeStateArtifact::new(1, head, b"aleo-native tentative poker state".to_vec()).unwrap()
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
        let state = tentative_state(transition.post_head);
        repository.admit(transition, payload, &state).unwrap();
        assert_eq!(repository.tentative_state(d(1)).unwrap(), state);
        let (_, first_lease) = repository.claim_for_proving(d(1), d(71), 101, 30).unwrap();
        drop(repository);

        let mut repository = Repository::open(&root).unwrap();
        assert_eq!(
            repository.finality().job(d(1)).unwrap().status,
            ProofStatus::Proving
        );
        assert_eq!(repository.tentative_state(d(1)).unwrap(), state);
        repository
            .record_proved(d(1), &first_lease.fence, proof, 103)
            .unwrap();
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
    fn repository_reclaims_expired_lease_and_rejects_stale_artifact() {
        let root = temp_root("lease_fence");
        let payload = b"fenced proving payload";
        let h0 = confirmed(20, 2, 90);
        let transition = job(1, h0.logical, logical(21, 6), payload);
        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        let state = tentative_state(transition.post_head);
        repository.admit(transition, payload, &state).unwrap();
        let (_, first) = repository.claim_for_proving(d(1), d(71), 100, 10).unwrap();
        drop(repository);

        let mut repository = Repository::open(&root).unwrap();
        assert_eq!(repository.expire_proving_leases(110).unwrap(), vec![d(1)]);
        let (_, second) = repository.claim_for_proving(d(1), d(72), 111, 10).unwrap();
        assert!(
            repository
                .record_proved(d(1), &first.fence, b"stale proof", 112)
                .is_err()
        );
        repository
            .record_proved(d(1), &second.fence, b"current proof", 112)
            .unwrap();
        assert_eq!(repository.proved_artifact(d(1)).unwrap(), b"current proof");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn admission_rejects_tentative_state_for_a_different_head_atomically() {
        let root = temp_root("state_head");
        let payload = b"state-bound proving payload";
        let h0 = confirmed(20, 2, 90);
        let transition = job(1, h0.logical, logical(21, 6), payload);
        let wrong = tentative_state(logical(22, 10));
        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        assert!(repository.admit(transition, payload, &wrong).is_err());
        assert!(repository.finality().job(d(1)).is_none());
        assert!(repository.tentative_state(d(1)).is_err());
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
        let overlay_manifest = parent_manifest;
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
        let state = tentative_state(transition.post_head);
        repository
            .admit_typed(transition, &payload, &state, &registry(&payload))
            .unwrap();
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
            repository
                .claim_typed_for_proving(d(1), d(71), 102, 30)
                .unwrap()
                .payload,
            payload
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn typed_payload_rejects_wrong_abi_and_parent_child_shape() {
        let pre = logical(20, 2);
        let post = logical(21, 6);
        let bad_binding = RelationBinding {
            circuit_id: d(21),
            manifest_digest: d(31),
            public_input_count: 25,
        };
        let bad_count = ProvingPayload::new(
            RelationKind::CheckContinue,
            bad_binding.clone(),
            None,
            statement(&bad_binding),
            None,
            pre,
            post,
            1,
            vec![1],
        );
        assert!(bad_count.is_err());

        let missing_child = ProvingPayload::new(
            RelationKind::CheckRoundAdvance,
            bad_binding.clone(),
            None,
            statement(&bad_binding),
            None,
            pre,
            post,
            1,
            vec![1],
        );
        assert!(missing_child.is_err());

        let good = RelationBinding {
            circuit_id: d(21),
            manifest_digest: d(31),
            public_input_count: RelationKind::CheckContinue.parent_public_input_count(),
        };
        let mut wrong_statement = statement(&good);
        wrong_statement.fields[2] = d(99);
        assert!(
            ProvingPayload::new(
                RelationKind::CheckContinue,
                good,
                None,
                wrong_statement,
                None,
                pre,
                post,
                1,
                vec![1],
            )
            .is_err()
        );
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
                .admit_typed(
                    job(1, pre, post, &bytes),
                    &payload,
                    &tentative_state(post),
                    &registry(&payload),
                )
                .is_err()
        );

        let mut wrong = h0;
        wrong.deadline_height += 1;
        assert!(
            repository
                .admit_confirmed_typed(
                    job(1, pre, post, &bytes),
                    &payload,
                    &tentative_state(post),
                    &registry(&payload),
                    wrong,
                    101,
                )
                .is_err()
        );
        repository
            .admit_confirmed_typed(
                job(1, pre, post, &bytes),
                &payload,
                &tentative_state(post),
                &registry(&payload),
                h0,
                101,
            )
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
                .admit_confirmed_typed(
                    job(1, pre, post, &bytes),
                    &payload,
                    &tentative_state(post),
                    &registry(&payload),
                    h0,
                    100,
                )
                .is_err()
        );
        repository
            .admit_confirmed_typed(
                job(1, pre, post, &bytes),
                &payload,
                &tentative_state(post),
                &registry(&payload),
                h0,
                101,
            )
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
                .admit_typed(
                    transition.clone(),
                    &payload,
                    &tentative_state(transition.post_head),
                    &registry(&payload),
                )
                .is_err()
        );
        repository
            .admit_confirmed_typed(
                transition.clone(),
                &payload,
                &tentative_state(transition.post_head),
                &registry(&payload),
                h0,
                101,
            )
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
                .admit_typed(
                    transition.clone(),
                    &payload,
                    &tentative_state(transition.post_head),
                    &registry(&payload),
                )
                .is_err()
        );
        repository
            .admit_confirmed_typed(
                transition.clone(),
                &payload,
                &tentative_state(transition.post_head),
                &registry(&payload),
                h0,
                101,
            )
            .unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn showdown_ready_is_bounded_async_and_terminal_must_wait_for_it() {
        let root = temp_root("showdown_ready");
        let h0 = confirmed(20, 2, 90);
        let pre = h0.logical;
        let ready_post = logical(21, 6);
        let ready_payload = typed_payload(
            RelationKind::ShowdownReady,
            pre,
            ready_post,
            d(21),
            d(31),
            None,
        );
        let ready_bytes = ready_payload.encode().unwrap();
        let ready_job = job(1, pre, ready_post, &ready_bytes);
        let terminal_post = logical(22, 7);
        let terminal_payload = typed_payload(
            RelationKind::ShowdownTerminal,
            ready_post,
            terminal_post,
            d(22),
            d(32),
            None,
        );
        let terminal_bytes = terminal_payload.encode().unwrap();
        let terminal_job = job(2, ready_post, terminal_post, &terminal_bytes);
        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        let ready_state = tentative_state(ready_job.post_head);
        repository
            .admit_typed(
                ready_job,
                &ready_payload,
                &ready_state,
                &registry(&ready_payload),
            )
            .unwrap();
        assert!(
            repository
                .admit_confirmed_typed(
                    terminal_job,
                    &terminal_payload,
                    &tentative_state(terminal_post),
                    &registry(&terminal_payload),
                    h0,
                    101,
                )
                .is_err()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rit_ready_is_bounded_async_and_rit_terminal_is_confirmed_only() {
        let root = temp_root("showdown_ready_rit");
        let h0 = confirmed(20, 2, 90);
        let pre = h0.logical;
        let ready_post = logical(21, 6);
        let ready_payload = typed_payload(
            RelationKind::ShowdownReadyRit,
            pre,
            ready_post,
            d(21),
            d(31),
            None,
        );
        let ready_bytes = ready_payload.encode().unwrap();
        let ready_job = job(1, pre, ready_post, &ready_bytes);
        let terminal_post = logical(22, 7);
        let terminal_payload = typed_payload(
            RelationKind::ShowdownTerminalRit,
            ready_post,
            terminal_post,
            d(22),
            d(32),
            None,
        );
        let terminal_bytes = terminal_payload.encode().unwrap();
        let terminal_job = job(2, ready_post, terminal_post, &terminal_bytes);
        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        repository
            .admit_typed(
                ready_job,
                &ready_payload,
                &tentative_state(ready_post),
                &registry(&ready_payload),
            )
            .unwrap();
        assert!(
            repository
                .admit_confirmed_typed(
                    terminal_job,
                    &terminal_payload,
                    &tentative_state(terminal_post),
                    &registry(&terminal_payload),
                    h0,
                    101,
                )
                .is_err()
        );
        assert_eq!(
            RelationKind::ShowdownReadyRit.finality_policy(),
            FinalityPolicy::BoundedAsync
        );
        assert_eq!(
            RelationKind::ShowdownTerminalRit.finality_policy(),
            FinalityPolicy::ConfirmedOnly(ConfirmedOperation::TerminalSettlement)
        );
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
        let state = tentative_state(transition.post_head);
        repository
            .admit_typed(transition, &payload, &state, &registry(&payload))
            .unwrap();
        let mut prover = FakeProver {
            binding,
            proof: b"typed varuna proof".to_vec(),
        };
        assert_eq!(
            repository
                .run_prover_once(&mut prover, &registry(&payload), 101, 1, 30)
                .unwrap(),
            Some(d(1))
        );
        assert_eq!(
            repository
                .prepare_next_submission(d(1), &mut FakeBuilder, &registry(&payload), 102)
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
