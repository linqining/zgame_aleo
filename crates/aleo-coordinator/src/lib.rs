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
    AleoFinalityObservation, AleoTableHead, Config as FinalityConfig, ConfirmedOperation,
    DEFAULT_PROVING_LEASE_SECONDS, Digest, FinalityError, FinalityState, HeadProgression, ProofJob,
    ProvingFence, ProvingLease, ReconcileOutcome, TableStatus,
};
use blake2::{Blake2b512, Digest as BlakeDigest};
use borsh::{BorshDeserialize, BorshSerialize};
use thiserror::Error;

const SCHEMA_VERSION: u32 = 6;
const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
const MAX_PROOF_BYTES: usize = 4 * 1024 * 1024;
const MAX_PROVED_ARTIFACT_BYTES: usize = 9 * 1024 * 1024;
pub const ALEO_VARUNA_PROOF_BYTES: usize = 957;
const MAX_TRANSACTION_BYTES: usize = 4 * 1024 * 1024;
const MAX_TENTATIVE_STATE_BYTES: usize = 16 * 1024 * 1024;
const PROVING_PAYLOAD_SCHEMA_VERSION: u16 = 3;
const PROVED_ARTIFACT_SCHEMA_VERSION: u16 = 1;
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
    CallRoundAdvance,
    RevealComplete,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
#[borsh(use_discriminant = true)]
#[repr(u8)]
pub enum AleoExecutionArgumentKind {
    ParentStatement = 1,
    ParentProof = 2,
    OverlayStatement = 3,
    OverlayProof = 4,
    ActorAddress = 5,
    ActorSignature = 6,
}

impl RelationKind {
    pub const fn parent_public_input_count(self) -> u16 {
        match self {
            Self::CheckContinue | Self::FoldContinue | Self::BettingTimeoutContinue => 21,
            Self::CallContinue => 22,
            Self::RaiseContinue | Self::BetContinue => 23,
            Self::CheckRoundAdvance => 25,
            Self::CallRoundAdvance => 26,
            Self::FoldUncontestedTerminal | Self::BettingTimeoutTerminal => 28,
            Self::NextHand => 28,
            Self::ShowdownTerminal | Self::ShowdownTerminalRit => 28,
            Self::ShowdownReady => 25,
            Self::ShowdownReadyRit => 25,
            Self::RevealComplete => 25,
        }
    }

    pub const fn overlay_public_input_count(self) -> Option<u16> {
        match self {
            Self::CheckRoundAdvance | Self::CallRoundAdvance => Some(19),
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
            Self::RevealComplete => None,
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
            | Self::BettingTimeoutContinue
            | Self::RevealComplete => EffectKind::Continue,
            Self::CheckRoundAdvance | Self::CallRoundAdvance => EffectKind::RoundAdvance,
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
            | Self::ShowdownTerminalRit
            | Self::ShowdownReady
            | Self::ShowdownReadyRit
            | Self::RevealComplete => AuthorityPolicy::Permissionless,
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

    /// Index in the exact Leo statement, including the leading verifier
    /// `1field`. Circuit public input `actor` is index 14 for the actor-bound
    /// relation families and therefore index 15 in the Leo statement.
    pub const fn actor_statement_index(self) -> Option<u16> {
        match self.authority_policy() {
            AuthorityPolicy::ActorSigner => Some(15),
            AuthorityPolicy::TableOperator | AuthorityPolicy::Permissionless => None,
        }
    }

    pub const fn execution_argument_kinds(self) -> &'static [AleoExecutionArgumentKind] {
        const ACTOR: &[AleoExecutionArgumentKind] = &[
            AleoExecutionArgumentKind::ParentStatement,
            AleoExecutionArgumentKind::ParentProof,
            AleoExecutionArgumentKind::ActorSignature,
            AleoExecutionArgumentKind::ActorAddress,
        ];
        const PERMISSIONLESS: &[AleoExecutionArgumentKind] = &[
            AleoExecutionArgumentKind::ParentStatement,
            AleoExecutionArgumentKind::ParentProof,
        ];
        const ROUND_ADVANCE: &[AleoExecutionArgumentKind] = &[
            AleoExecutionArgumentKind::ParentStatement,
            AleoExecutionArgumentKind::ParentProof,
            AleoExecutionArgumentKind::OverlayStatement,
            AleoExecutionArgumentKind::OverlayProof,
            AleoExecutionArgumentKind::ActorSignature,
            AleoExecutionArgumentKind::ActorAddress,
        ];
        match self {
            Self::CheckRoundAdvance | Self::CallRoundAdvance => ROUND_ADVANCE,
            _ if matches!(self.authority_policy(), AuthorityPolicy::ActorSigner) => ACTOR,
            _ => PERMISSIONLESS,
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
    /// Manifest-authenticated source for the address argument of ActorSigner
    /// Leo functions. Other authority policies omit the explicit argument.
    pub actor_statement_index: Option<u16>,
    pub execution_argument_kinds: Vec<AleoExecutionArgumentKind>,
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
            || self.actor_statement_index != self.relation.actor_statement_index()
            || self.execution_argument_kinds != self.relation.execution_argument_kinds()
            || self
                .actor_statement_index
                .is_some_and(|index| index >= self.parent.public_input_count + 1)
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
    /// One-shot authorization signed by the proof-bound actor before proving.
    /// It signs the complete parent Leo statement, so the executor cannot
    /// change the relation, amount, roots, sequence, transition or nullifier.
    pub actor_authorization: Option<ActorAuthorization>,
    pub pre_head: aleo_finality::LogicalHead,
    pub post_head: aleo_finality::LogicalHead,
    pub witness_codec: u16,
    pub witness: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ActorAuthorization {
    pub address: String,
    pub address_field: Digest,
    pub signature: String,
}

impl ActorAuthorization {
    fn validate(&self) -> Result<()> {
        if !canonical_aleo_address(&self.address)
            || self.address_field == [0; 32]
            || !canonical_aleo_signature(&self.signature)
        {
            return Err(RepositoryError::Corruption(
                "actor authorization is not canonically encoded".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedProvingPayload {
    pub payload: ProvingPayload,
    pub lease: ProvingLease,
}

/// Authenticated output of one relation worker. RoundAdvance deliberately
/// carries two independently keyed proofs; every other relation carries only
/// the parent proof. Persisting this envelope instead of opaque proof bytes
/// prevents transaction construction from guessing which proof it received.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ProvedArtifact {
    pub schema_version: u16,
    pub relation: RelationKind,
    pub parent_circuit_id: Digest,
    pub parent_manifest_digest: Digest,
    pub overlay_circuit_id: Option<Digest>,
    pub overlay_manifest_digest: Option<Digest>,
    pub parent_proof: Vec<u8>,
    pub overlay_proof: Option<Vec<u8>>,
}

impl ProvedArtifact {
    pub fn new(
        payload: &ProvingPayload,
        parent_proof: Vec<u8>,
        overlay_proof: Option<Vec<u8>>,
    ) -> Result<Self> {
        let artifact = Self {
            schema_version: PROVED_ARTIFACT_SCHEMA_VERSION,
            relation: payload.relation,
            parent_circuit_id: payload.parent.circuit_id,
            parent_manifest_digest: payload.parent.manifest_digest,
            overlay_circuit_id: payload.overlay.as_ref().map(|binding| binding.circuit_id),
            overlay_manifest_digest: payload
                .overlay
                .as_ref()
                .map(|binding| binding.manifest_digest),
            parent_proof,
            overlay_proof,
        };
        artifact.validate()?;
        artifact.validate_payload(payload)?;
        Ok(artifact)
    }

    fn validate(&self) -> Result<()> {
        if self.schema_version != PROVED_ARTIFACT_SCHEMA_VERSION
            || self.parent_circuit_id == [0; 32]
            || self.parent_manifest_digest == [0; 32]
            || self.parent_proof.len() != ALEO_VARUNA_PROOF_BYTES
            || self.overlay_circuit_id.is_some() != self.overlay_manifest_digest.is_some()
            || self.overlay_circuit_id.is_some() != self.overlay_proof.is_some()
            || self.overlay_circuit_id == Some([0; 32])
            || self.overlay_manifest_digest == Some([0; 32])
            || self
                .overlay_manifest_digest
                .is_some_and(|digest| digest != self.parent_manifest_digest)
            || self.relation.overlay_public_input_count().is_some() != self.overlay_proof.is_some()
            || self
                .overlay_proof
                .as_ref()
                .is_some_and(|proof| proof.len() != ALEO_VARUNA_PROOF_BYTES)
        {
            return Err(RepositoryError::Corruption(
                "proved artifact shape or authenticated binding is not canonical".into(),
            ));
        }
        validate_len(&self.parent_proof, MAX_PROOF_BYTES, "parent Varuna proof")?;
        if let Some(proof) = &self.overlay_proof {
            validate_len(proof, MAX_PROOF_BYTES, "overlay Varuna proof")?;
        }
        Ok(())
    }

    fn validate_payload(&self, payload: &ProvingPayload) -> Result<()> {
        self.validate()?;
        if self.relation != payload.relation
            || self.parent_circuit_id != payload.parent.circuit_id
            || self.parent_manifest_digest != payload.parent.manifest_digest
            || self.overlay_circuit_id != payload.overlay.as_ref().map(|binding| binding.circuit_id)
            || self.overlay_manifest_digest
                != payload
                    .overlay
                    .as_ref()
                    .map(|binding| binding.manifest_digest)
        {
            return Err(RepositoryError::Corruption(
                "proved artifact differs from its typed proving payload".into(),
            ));
        }
        Ok(())
    }

    fn validate_job(&self, job: &ProofJob) -> Result<()> {
        self.validate()?;
        if self.parent_circuit_id != job.circuit_id
            || self.parent_manifest_digest != job.manifest_digest
            || self.overlay_circuit_id != job.overlay_circuit_id
            || self.overlay_manifest_digest != job.overlay_manifest_digest
        {
            return Err(RepositoryError::Corruption(
                "proved artifact differs from its proof job".into(),
            ));
        }
        Ok(())
    }

    fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let bytes = borsh::to_vec(self).map_err(|error| {
            RepositoryError::Corruption(format!("encode proved artifact: {error}"))
        })?;
        validate_len(&bytes, MAX_PROVED_ARTIFACT_BYTES, "encoded proved artifact")?;
        Ok(bytes)
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        validate_len(bytes, MAX_PROVED_ARTIFACT_BYTES, "encoded proved artifact")?;
        let artifact = Self::try_from_slice(bytes).map_err(|error| {
            RepositoryError::Corruption(format!("decode proved artifact: {error}"))
        })?;
        artifact.validate()?;
        Ok(artifact)
    }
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
        actor_authorization: Option<ActorAuthorization>,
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
            actor_authorization,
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
        match (
            self.relation.actor_statement_index(),
            &self.actor_authorization,
        ) {
            (Some(index), Some(authorization)) => {
                authorization.validate()?;
                let actor = self
                    .parent_statement
                    .fields
                    .get(usize::from(index))
                    .copied()
                    .ok_or_else(|| {
                        RepositoryError::Corruption(
                            "actor index escapes the authenticated parent statement".into(),
                        )
                    })?;
                if actor != authorization.address_field {
                    return Err(RepositoryError::Corruption(
                        "actor authorization address differs from the Varuna statement".into(),
                    ));
                }
            }
            (Some(_), None) => {
                return Err(RepositoryError::Corruption(
                    "actor-bound relation is missing its one-shot authorization".into(),
                ));
            }
            (None, Some(_)) => {
                return Err(RepositoryError::Corruption(
                    "non-actor relation unexpectedly carries actor authorization".into(),
                ));
            }
            (None, None) => {}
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

/// Canonical, transport-independent Aleo execution input. This is the exact
/// program/function/argument sequence that a concrete snarkVM signer must
/// sign; RPC JSON and REST encodings deliberately remain outside this layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AleoExecutionRequest {
    pub relation: RelationKind,
    pub program: String,
    pub function: String,
    pub arguments: Vec<AleoExecutionArgument>,
    pub deployment_artifact_digest: Digest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AleoExecutionArgument {
    FieldArray(Vec<Digest>),
    Proof(Vec<u8>),
    Address(String),
    Signature(String),
}

impl AleoExecutionRequest {
    pub fn build(
        job: &ProofJob,
        payload: &ProvingPayload,
        proof: &ProvedArtifact,
        deployment: &AuthenticatedRelationDeployment,
    ) -> Result<Self> {
        payload.validate()?;
        deployment.validate_payload(payload)?;
        payload.validate_job(job)?;
        proof.validate_job(job)?;
        proof.validate_payload(payload)?;

        let actor_authorization = payload.actor_authorization.as_ref();

        let mut arguments = Vec::with_capacity(deployment.execution_argument_kinds.len());
        for kind in &deployment.execution_argument_kinds {
            arguments.push(match kind {
                AleoExecutionArgumentKind::ParentStatement => {
                    AleoExecutionArgument::FieldArray(payload.parent_statement.fields.clone())
                }
                AleoExecutionArgumentKind::ParentProof => {
                    AleoExecutionArgument::Proof(proof.parent_proof.clone())
                }
                AleoExecutionArgumentKind::OverlayStatement => AleoExecutionArgument::FieldArray(
                    payload
                        .overlay_statement
                        .as_ref()
                        .ok_or_else(|| {
                            RepositoryError::Corruption(
                                "authenticated execution ABI requires an overlay statement".into(),
                            )
                        })?
                        .fields
                        .clone(),
                ),
                AleoExecutionArgumentKind::OverlayProof => {
                    AleoExecutionArgument::Proof(proof.overlay_proof.clone().ok_or_else(|| {
                        RepositoryError::Corruption(
                            "authenticated execution ABI requires an overlay proof".into(),
                        )
                    })?)
                }
                AleoExecutionArgumentKind::ActorAddress => AleoExecutionArgument::Address(
                    actor_authorization
                        .map(|authorization| authorization.address.clone())
                        .ok_or_else(|| {
                            RepositoryError::Corruption(
                                "authenticated execution ABI requires an actor address".into(),
                            )
                        })?,
                ),
                AleoExecutionArgumentKind::ActorSignature => AleoExecutionArgument::Signature(
                    actor_authorization
                        .map(|authorization| authorization.signature.clone())
                        .ok_or_else(|| {
                            RepositoryError::Corruption(
                                "authenticated execution ABI requires an actor signature".into(),
                            )
                        })?,
                ),
            });
        }

        let request = Self {
            relation: payload.relation,
            program: deployment.leo_program.clone(),
            function: deployment.leo_function.clone(),
            arguments,
            deployment_artifact_digest: deployment.artifact_digest,
        };
        request.validate(deployment)?;
        Ok(request)
    }

    fn validate(&self, deployment: &AuthenticatedRelationDeployment) -> Result<()> {
        if self.relation != deployment.relation
            || self.program != deployment.leo_program
            || self.function != deployment.leo_function
            || self.program.is_empty()
            || self.function.is_empty()
            || self.deployment_artifact_digest != deployment.artifact_digest
            || self.arguments.len() != deployment.execution_argument_kinds.len()
        {
            return Err(RepositoryError::Corruption(
                "Aleo execution request differs from the authenticated deployment ABI".into(),
            ));
        }
        Ok(())
    }
}

fn canonical_aleo_address(address: &str) -> bool {
    address.starts_with("aleo1")
        && address.len() >= 8
        && address.len() <= 128
        && address
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

fn canonical_aleo_signature(signature: &str) -> bool {
    signature.starts_with("sign1")
        && signature.len() >= 16
        && signature.len() <= 256
        && signature
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProvingFailure {
    Retryable(String),
    Permanent(String),
}

pub trait RelationProver {
    fn binding(&self) -> WorkerBinding;
    fn prove(
        &mut self,
        payload: &ProvingPayload,
    ) -> std::result::Result<ProvedArtifact, ProvingFailure>;
}

pub trait AleoExecutionSigner {
    fn sign_exact(
        &mut self,
        request: &AleoExecutionRequest,
    ) -> std::result::Result<SignedTransaction, String>;
}

/// Admission boundary for network-specific actor signatures. The coordinator
/// owns the durable queue but deliberately does not depend on snarkVM account
/// types, so an Aleo adapter must authenticate actor-bound payloads before any
/// proving work is persisted.
pub trait ActorAuthorizationVerifier {
    fn verify_actor_authorization(
        &self,
        payload: &ProvingPayload,
    ) -> std::result::Result<(), String>;
}

pub trait AleoRpc {
    fn broadcast_exact(&mut self, transaction: &[u8]) -> std::result::Result<(), String>;

    /// Return only evidence whose transaction inclusion and `table_head`
    /// mapping were authenticated at the same finalized Aleo height.
    fn finalized_observation(
        &mut self,
        transaction_id: &str,
        table_id: Digest,
        expected_request: &AleoExecutionRequest,
    ) -> std::result::Result<Option<AleoFinalityObservation>, String>;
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
        Self::open_with_config(root, FinalityConfig::default())
    }

    /// Open a repository with an exact persisted finality configuration.
    /// Existing repositories reject a mismatched runtime configuration instead
    /// of silently changing their speculative safety window after restart.
    pub fn open_with_config(root: impl AsRef<Path>, config: FinalityConfig) -> Result<Self> {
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
            Snapshot {
                schema_version: SCHEMA_VERSION,
                finality: FinalityState::new(config)?,
                outbox: BTreeMap::new(),
                tentative_states: BTreeMap::new(),
            }
        };
        if snapshot.finality.config() != config {
            return Err(RepositoryError::Corruption(format!(
                "persisted finality config {:?} differs from requested {:?}",
                snapshot.finality.config(),
                config
            )));
        }
        snapshot.finality.recover_after_restart();
        let repository = Self {
            root,
            snapshot_path,
            snapshot,
        };
        repository.persist()?;
        Ok(repository)
    }

    /// Persistently change finality limits only after all tentative work has
    /// drained. Production can therefore move from a strict window of one to a
    /// responsive window of two without changing relation manifests.
    pub fn reconfigure_finality(&mut self, config: FinalityConfig) -> Result<()> {
        let mut candidate = self.snapshot.clone();
        candidate.finality.reconfigure(config)?;
        self.commit(candidate)
    }

    pub const fn finality(&self) -> &FinalityState {
        &self.snapshot.finality
    }

    pub fn table_status(&self, table_id: Digest) -> Result<TableStatus> {
        Ok(self.snapshot.finality.table_status(table_id)?)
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
                proof.validate_payload(&claimed.payload)?;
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

    pub fn prepare_next_submission<S: AleoExecutionSigner, R: DeploymentRegistry>(
        &mut self,
        table_id: Digest,
        signer: &mut S,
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
        let deployment = authenticated_deployment(registry, &payload)?;
        let proof = self.proved_artifact(job_id)?;
        let request = AleoExecutionRequest::build(&job, &payload, &proof, &deployment)?;
        let transaction = signer
            .sign_exact(&request)
            .map_err(RepositoryError::Adapter)?;
        if transaction.transaction_id.is_empty() || transaction.bytes.is_empty() {
            return Err(RepositoryError::Adapter(
                "transaction builder returned an empty signed transaction".into(),
            ));
        }
        self.prepare_submission(job_id, transaction.transaction_id, &transaction.bytes, now)?;
        Ok(Some(job_id))
    }

    /// Build the next exact execution request without holding a repository
    /// lock while a concrete signer generates the outer Aleo execution proof.
    /// The returned request is reconstructed from durable payload, proof and
    /// authenticated deployment material and is revalidated again when the
    /// signed transaction is persisted.
    pub fn next_execution_request<R: DeploymentRegistry>(
        &self,
        registry: &R,
    ) -> Result<Option<(Digest, AleoExecutionRequest)>> {
        let Some(job) = self.snapshot.finality.next_submittable_any() else {
            return Ok(None);
        };
        Ok(Some((
            job.job_id,
            self.execution_request(job.job_id, registry)?,
        )))
    }

    pub fn execution_request<R: DeploymentRegistry>(
        &self,
        job_id: Digest,
        registry: &R,
    ) -> Result<AleoExecutionRequest> {
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?;
        let payload = self.typed_payload(job_id)?;
        let deployment = authenticated_deployment(registry, &payload)?;
        let proof = self.proved_artifact(job_id)?;
        AleoExecutionRequest::build(job, &payload, &proof, &deployment)
    }

    /// Persist a transaction produced outside the repository critical
    /// section. All durable inputs are rebuilt before accepting it, so a
    /// signer cannot race a changed job or deployment binding.
    pub fn prepare_signed_submission<R: DeploymentRegistry>(
        &mut self,
        job_id: Digest,
        request: &AleoExecutionRequest,
        transaction: SignedTransaction,
        registry: &R,
        now: u64,
    ) -> Result<()> {
        let expected = self.execution_request(job_id, registry)?;
        if &expected != request {
            return Err(RepositoryError::Corruption(
                "signed execution request differs from durable proof material".into(),
            ));
        }
        self.prepare_submission(job_id, transaction.transaction_id, &transaction.bytes, now)?;
        Ok(())
    }

    pub fn prepared_job_ids(&self) -> Vec<Digest> {
        self.snapshot
            .finality
            .job_ids_with_status(aleo_finality::ProofStatus::Prepared)
    }

    pub fn submitted_job_ids(&self) -> Vec<Digest> {
        self.snapshot
            .finality
            .job_ids_with_status(aleo_finality::ProofStatus::Submitted)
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

    pub fn reconcile_submitted<R: AleoRpc, D: DeploymentRegistry>(
        &mut self,
        job_id: Digest,
        rpc: &mut R,
        registry: &D,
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
        let request = self.execution_request(job_id, registry)?;
        let observation = rpc
            .finalized_observation(&transaction_id, job.pre_head.table_id, &request)
            .map_err(RepositoryError::Adapter)?;
        let Some(observation) = observation else {
            return Ok(None);
        };
        self.reconcile_finalized(job_id, &observation, now)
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

    pub fn admit_typed<R: DeploymentRegistry, V: ActorAuthorizationVerifier>(
        &mut self,
        job: ProofJob,
        payload: &ProvingPayload,
        state: &TentativeStateArtifact,
        registry: &R,
        authorization_verifier: &V,
    ) -> Result<()> {
        authenticated_deployment(registry, payload)?;
        payload.validate_job(&job)?;
        if payload.relation.actor_statement_index().is_some() {
            authorization_verifier
                .verify_actor_authorization(payload)
                .map_err(RepositoryError::Adapter)?;
        }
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
    pub fn admit_confirmed_typed<R: DeploymentRegistry, V: ActorAuthorizationVerifier>(
        &mut self,
        job: ProofJob,
        payload: &ProvingPayload,
        state: &TentativeStateArtifact,
        registry: &R,
        authorization_verifier: &V,
        observed_head: AleoTableHead,
        observed_finalized_height: u32,
    ) -> Result<()> {
        authenticated_deployment(registry, payload)?;
        payload.validate_job(&job)?;
        if payload.relation.actor_statement_index().is_some() {
            authorization_verifier
                .verify_actor_authorization(payload)
                .map_err(RepositoryError::Adapter)?;
        }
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

    pub fn proved_artifact(&self, job_id: Digest) -> Result<ProvedArtifact> {
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?;
        let digest = job
            .proof_digest
            .ok_or_else(|| RepositoryError::Corruption("proof digest is missing".into()))?;
        let bytes = self.load_checked(SidecarKind::Proof, digest, MAX_PROVED_ARTIFACT_BYTES)?;
        let artifact = ProvedArtifact::decode(&bytes)?;
        artifact.validate_job(job)?;
        let payload = self.typed_payload(job_id)?;
        artifact.validate_payload(&payload)?;
        Ok(artifact)
    }

    pub fn record_proved(
        &mut self,
        job_id: Digest,
        fence: &ProvingFence,
        proof: &ProvedArtifact,
        now: u64,
    ) -> Result<Digest> {
        let job = self
            .snapshot
            .finality
            .job(job_id)
            .ok_or(FinalityError::UnknownJob)?;
        proof.validate_job(job)?;
        let payload = self.typed_payload(job_id)?;
        proof.validate_payload(&payload)?;
        let bytes = proof.encode()?;
        let digest = proof_digest(&bytes);
        self.store_sidecar(SidecarKind::Proof, digest, &bytes)?;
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
        observation: &AleoFinalityObservation,
        now: u64,
    ) -> Result<ReconcileOutcome> {
        let mut candidate = self.snapshot.clone();
        let outcome = candidate
            .finality
            .reconcile_finalized(job_id, observation, now)?;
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
    domain_digest(b"zgame.aleo.async.proved-artifact.v1", bytes)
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

    struct StructuralAuthorizationVerifier;

    impl ActorAuthorizationVerifier for StructuralAuthorizationVerifier {
        fn verify_actor_authorization(
            &self,
            payload: &ProvingPayload,
        ) -> std::result::Result<(), String> {
            payload
                .actor_authorization
                .as_ref()
                .map(|_| ())
                .ok_or_else(|| "missing actor authorization".into())
        }
    }

    struct RejectAuthorizationVerifier;

    impl ActorAuthorizationVerifier for RejectAuthorizationVerifier {
        fn verify_actor_authorization(
            &self,
            _payload: &ProvingPayload,
        ) -> std::result::Result<(), String> {
            Err("invalid one-shot actor signature".into())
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
            actor_statement_index: payload.relation.actor_statement_index(),
            execution_argument_kinds: payload.relation.execution_argument_kinds().to_vec(),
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
            execution_status: aleo_finality::AleoExecutionStatus::Accepted,
            table_head: Some(head),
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
        let mut parent_statement = statement(&parent);
        let actor_authorization = relation.actor_statement_index().map(|index| {
            parent_statement.fields[usize::from(index)] = d(88);
            ActorAuthorization {
                address: "aleo1testactor".into(),
                address_field: d(88),
                signature: "sign1testactorsignature".into(),
            }
        });
        ProvingPayload::new(
            relation,
            parent.clone(),
            overlay.clone(),
            parent_statement,
            overlay.as_ref().map(statement),
            actor_authorization,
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

    fn strict_config() -> FinalityConfig {
        FinalityConfig {
            max_unconfirmed_per_table: 1,
            max_unconfirmed_global: 64,
            max_proving_attempts: 8,
        }
    }

    fn responsive_config() -> FinalityConfig {
        FinalityConfig {
            max_unconfirmed_per_table: 2,
            max_unconfirmed_global: 64,
            max_proving_attempts: 8,
        }
    }

    fn tentative_state(head: LogicalHead) -> TentativeStateArtifact {
        TentativeStateArtifact::new(1, head, b"aleo-native tentative poker state".to_vec()).unwrap()
    }

    fn proved(payload: &ProvingPayload, parent: &[u8], overlay: Option<&[u8]>) -> ProvedArtifact {
        ProvedArtifact::new(payload, repeated_proof(parent), overlay.map(repeated_proof)).unwrap()
    }

    fn repeated_proof(seed: &[u8]) -> Vec<u8> {
        assert!(!seed.is_empty());
        seed.iter()
            .copied()
            .cycle()
            .take(ALEO_VARUNA_PROOF_BYTES)
            .collect()
    }

    #[test]
    fn sidecars_outbox_restart_and_exact_reconciliation_are_durable() {
        let root = temp_root("durable");
        let h0 = confirmed(20, 2, 90);
        let typed = typed_payload(
            RelationKind::CheckContinue,
            h0.logical,
            logical(21, 6),
            d(21),
            d(31),
            None,
        );
        let payload = typed.encode().unwrap();
        let proof = proved(&typed, b"varuna proof", None);
        let transaction = b"exact deterministic signed Aleo transaction";
        let transition = job(1, h0.logical, logical(21, 6), &payload);
        let expected = transition.expected_aleo_head.finalized_at(200).unwrap();

        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        let state = tentative_state(transition.post_head);
        repository.admit(transition, &payload, &state).unwrap();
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
            .record_proved(d(1), &first_lease.fence, &proof, 103)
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
                .reconcile_finalized(d(1), &observation("at1transition21", 200, expected), 107,)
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
    fn persisted_finality_profile_cannot_change_implicitly_on_restart() {
        let root = temp_root("persisted_finality_profile");
        let repository = Repository::open_with_config(&root, strict_config()).unwrap();
        assert_eq!(repository.finality().config(), strict_config());
        drop(repository);

        assert!(Repository::open_with_config(&root, responsive_config()).is_err());
        let reopened = Repository::open_with_config(&root, strict_config()).unwrap();
        assert_eq!(reopened.finality().config(), strict_config());
        drop(reopened);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn repository_reconfiguration_requires_a_drained_window() {
        let root = temp_root("finality_reconfiguration");
        let h0 = confirmed(20, 2, 90);
        let payload = typed_payload(
            RelationKind::CheckContinue,
            h0.logical,
            logical(21, 6),
            d(21),
            d(31),
            None,
        );
        let bytes = payload.encode().unwrap();
        let transition = job(1, h0.logical, logical(21, 6), &bytes);
        let mut repository = Repository::open_with_config(&root, strict_config()).unwrap();
        repository.register_table(h0).unwrap();
        repository
            .admit_typed(
                transition,
                &payload,
                &tentative_state(payload.post_head),
                &registry(&payload),
                &StructuralAuthorizationVerifier,
            )
            .unwrap();
        assert!(
            repository
                .reconfigure_finality(responsive_config())
                .is_err()
        );
        drop(repository);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn repository_reclaims_expired_lease_and_rejects_stale_artifact() {
        let root = temp_root("lease_fence");
        let h0 = confirmed(20, 2, 90);
        let typed = typed_payload(
            RelationKind::CheckContinue,
            h0.logical,
            logical(21, 6),
            d(21),
            d(31),
            None,
        );
        let payload = typed.encode().unwrap();
        let transition = job(1, h0.logical, logical(21, 6), &payload);
        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();
        let state = tentative_state(transition.post_head);
        repository.admit(transition, &payload, &state).unwrap();
        let (_, first) = repository.claim_for_proving(d(1), d(71), 100, 10).unwrap();
        drop(repository);

        let mut repository = Repository::open(&root).unwrap();
        assert_eq!(repository.expire_proving_leases(110).unwrap(), vec![d(1)]);
        let (_, second) = repository.claim_for_proving(d(1), d(72), 111, 10).unwrap();
        assert!(
            repository
                .record_proved(
                    d(1),
                    &first.fence,
                    &proved(&typed, b"stale proof", None),
                    112,
                )
                .is_err()
        );
        let current = proved(&typed, b"current proof", None);
        repository
            .record_proved(d(1), &second.fence, &current, 112)
            .unwrap();
        assert_eq!(repository.proved_artifact(d(1)).unwrap(), current);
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
            .admit_typed(
                transition,
                &payload,
                &state,
                &registry(&payload),
                &StructuralAuthorizationVerifier,
            )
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
    fn invalid_actor_authorization_is_rejected_before_durable_admission() {
        let root = temp_root("invalid_actor_authorization");
        let h0 = confirmed(20, 2, 90);
        let pre = h0.logical;
        let post = logical(21, 6);
        let payload = typed_payload(RelationKind::CheckContinue, pre, post, d(21), d(31), None);
        let bytes = payload.encode().unwrap();
        let transition = job(1, pre, post, &bytes);
        let mut repository = Repository::open(&root).unwrap();
        repository.register_table(h0).unwrap();

        assert!(
            repository
                .admit_typed(
                    transition,
                    &payload,
                    &tentative_state(post),
                    &registry(&payload),
                    &RejectAuthorizationVerifier,
                )
                .is_err()
        );
        assert!(repository.finality().job(d(1)).is_none());
        assert_eq!(
            repository.finality().table(d(1)).unwrap().tentative_head,
            pre
        );
        assert!(repository.tentative_state(d(1)).is_err());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn exact_execution_request_covers_every_relation_abi() {
        let pre = logical(20, 2);
        for (ordinal, relation) in [
            RelationKind::CheckContinue,
            RelationKind::CallContinue,
            RelationKind::RaiseContinue,
            RelationKind::BetContinue,
            RelationKind::FoldContinue,
            RelationKind::CheckRoundAdvance,
            RelationKind::FoldUncontestedTerminal,
            RelationKind::BettingTimeoutContinue,
            RelationKind::BettingTimeoutTerminal,
            RelationKind::NextHand,
            RelationKind::ShowdownTerminal,
            RelationKind::ShowdownReady,
            RelationKind::ShowdownReadyRit,
            RelationKind::ShowdownTerminalRit,
            RelationKind::CallRoundAdvance,
        ]
        .into_iter()
        .enumerate()
        {
            let mut post = logical(21, 6);
            if relation == RelationKind::NextHand {
                post.hand_id = pre.hand_id + 1;
                post.call_seq = 0;
            }
            let circuit = d(21 + ordinal as u8);
            let manifest = d(51 + ordinal as u8);
            let overlay = matches!(
                relation,
                RelationKind::CheckRoundAdvance | RelationKind::CallRoundAdvance
            )
            .then_some((d(91), manifest));
            let payload = typed_payload(relation, pre, post, circuit, manifest, overlay);
            let bytes = payload.encode().unwrap();
            let mut transition = job(1, pre, post, &bytes);
            transition.circuit_id = circuit;
            transition.manifest_digest = manifest;
            transition.overlay_circuit_id = overlay.map(|binding| binding.0);
            transition.overlay_manifest_digest = overlay.map(|binding| binding.1);
            transition.expected_aleo_head.circuit_id = circuit;
            transition.expected_aleo_head.manifest_digest = manifest;
            let artifact = proved(
                &payload,
                b"parent proof",
                overlay.map(|_| b"overlay proof".as_slice()),
            );
            let deployment = registry(&payload).0;
            let request =
                AleoExecutionRequest::build(&transition, &payload, &artifact, &deployment).unwrap();
            assert_eq!(request.relation, relation);
            assert_eq!(
                request.arguments.len(),
                relation.execution_argument_kinds().len()
            );
            for (argument, kind) in request
                .arguments
                .iter()
                .zip(relation.execution_argument_kinds())
            {
                assert!(matches!(
                    (argument, kind),
                    (
                        AleoExecutionArgument::FieldArray(_),
                        AleoExecutionArgumentKind::ParentStatement
                            | AleoExecutionArgumentKind::OverlayStatement
                    ) | (
                        AleoExecutionArgument::Proof(_),
                        AleoExecutionArgumentKind::ParentProof
                            | AleoExecutionArgumentKind::OverlayProof
                    ) | (
                        AleoExecutionArgument::Address(_),
                        AleoExecutionArgumentKind::ActorAddress
                    ) | (
                        AleoExecutionArgument::Signature(_),
                        AleoExecutionArgumentKind::ActorSignature
                    )
                ));
            }
        }
    }

    #[test]
    fn execution_request_rejects_missing_or_spliced_actor_authorization() {
        let pre = logical(20, 2);
        let post = logical(21, 6);
        let payload = typed_payload(RelationKind::CheckContinue, pre, post, d(21), d(31), None);
        let bytes = payload.encode().unwrap();
        let transition = job(1, pre, post, &bytes);
        let artifact = proved(&payload, b"parent proof", None);
        let deployment = registry(&payload).0;
        let mut missing = payload.clone();
        missing.actor_authorization = None;
        assert!(
            AleoExecutionRequest::build(&transition, &missing, &artifact, &deployment).is_err()
        );

        let mut spliced = payload.clone();
        spliced.actor_authorization = Some(ActorAuthorization {
            address: "aleo1wrongactor".into(),
            address_field: d(89),
            signature: "sign1wrongactorsignature".into(),
        });
        assert!(
            AleoExecutionRequest::build(&transition, &spliced, &artifact, &deployment).is_err()
        );
    }

    #[test]
    fn round_advance_proved_artifact_requires_two_bound_proofs() {
        let pre = logical(20, 2);
        let post = logical(21, 6);
        let payload = typed_payload(
            RelationKind::CheckRoundAdvance,
            pre,
            post,
            d(21),
            d(31),
            Some((d(51), d(31))),
        );
        assert!(ProvedArtifact::new(&payload, b"parent proof".to_vec(), None).is_err());
        let artifact = proved(&payload, b"parent proof", Some(b"overlay proof"));
        assert_eq!(artifact.overlay_circuit_id, Some(d(51)));
        assert_eq!(
            artifact.overlay_proof,
            Some(repeated_proof(b"overlay proof"))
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
                    &StructuralAuthorizationVerifier,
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
                    &StructuralAuthorizationVerifier,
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
                &StructuralAuthorizationVerifier,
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
                    &StructuralAuthorizationVerifier,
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
                &StructuralAuthorizationVerifier,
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
                    &StructuralAuthorizationVerifier,
                )
                .is_err()
        );
        repository
            .admit_confirmed_typed(
                transition.clone(),
                &payload,
                &tentative_state(transition.post_head),
                &registry(&payload),
                &StructuralAuthorizationVerifier,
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
                    &StructuralAuthorizationVerifier,
                )
                .is_err()
        );
        repository
            .admit_confirmed_typed(
                transition.clone(),
                &payload,
                &tentative_state(transition.post_head),
                &registry(&payload),
                &StructuralAuthorizationVerifier,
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
                &StructuralAuthorizationVerifier,
            )
            .unwrap();
        assert!(
            repository
                .admit_confirmed_typed(
                    terminal_job,
                    &terminal_payload,
                    &tentative_state(terminal_post),
                    &registry(&terminal_payload),
                    &StructuralAuthorizationVerifier,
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
                &StructuralAuthorizationVerifier,
            )
            .unwrap();
        assert!(
            repository
                .admit_confirmed_typed(
                    terminal_job,
                    &terminal_payload,
                    &tentative_state(terminal_post),
                    &registry(&terminal_payload),
                    &StructuralAuthorizationVerifier,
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
        parent_proof: Vec<u8>,
        overlay_proof: Option<Vec<u8>>,
    }

    impl RelationProver for FakeProver {
        fn binding(&self) -> WorkerBinding {
            self.binding
        }

        fn prove(
            &mut self,
            payload: &ProvingPayload,
        ) -> std::result::Result<ProvedArtifact, ProvingFailure> {
            ProvedArtifact::new(
                payload,
                self.parent_proof.clone(),
                self.overlay_proof.clone(),
            )
            .map_err(|error| ProvingFailure::Permanent(error.to_string()))
        }
    }

    struct FakeSigner;

    impl AleoExecutionSigner for FakeSigner {
        fn sign_exact(
            &mut self,
            request: &AleoExecutionRequest,
        ) -> std::result::Result<SignedTransaction, String> {
            if request.program != "zgame_poker_betting_v1.aleo"
                || request.function != "test_relation"
                || request.arguments.len() != 4
                || request.arguments[1]
                    != AleoExecutionArgument::Proof(repeated_proof(b"typed varuna proof"))
                || request.arguments[2]
                    != AleoExecutionArgument::Signature("sign1testactorsignature".into())
                || request.arguments[3] != AleoExecutionArgument::Address("aleo1testactor".into())
            {
                return Err("signer received a non-canonical execution request".into());
            }
            Ok(SignedTransaction {
                transaction_id: "at1typedtransition".into(),
                bytes: b"exact typed signed transaction".to_vec(),
            })
        }
    }

    struct FakeRpc {
        expected_transaction: Vec<u8>,
        observation: Option<AleoFinalityObservation>,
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
            _expected_request: &AleoExecutionRequest,
        ) -> std::result::Result<Option<AleoFinalityObservation>, String> {
            if transaction_id != "at1typedtransition" {
                return Err("wrong transaction ID".into());
            }
            Ok(self.observation.clone())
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
            .admit_typed(
                transition,
                &payload,
                &state,
                &registry(&payload),
                &StructuralAuthorizationVerifier,
            )
            .unwrap();
        let mut prover = FakeProver {
            binding,
            parent_proof: repeated_proof(b"typed varuna proof"),
            overlay_proof: None,
        };
        let deployment_registry = registry(&payload);
        assert_eq!(
            repository
                .run_prover_once(&mut prover, &deployment_registry, 101, 1, 30)
                .unwrap(),
            Some(d(1))
        );
        let (job_id, request) = repository
            .next_execution_request(&deployment_registry)
            .unwrap()
            .expect("proved job must be submittable");
        assert_eq!(job_id, d(1));
        let signed = FakeSigner.sign_exact(&request).unwrap();
        let mut tampered = request.clone();
        tampered.function.push_str("_tampered");
        assert!(
            repository
                .prepare_signed_submission(
                    job_id,
                    &tampered,
                    signed.clone(),
                    &deployment_registry,
                    102,
                )
                .is_err()
        );
        assert_eq!(
            repository.finality().job(job_id).unwrap().status,
            ProofStatus::Proved
        );
        repository
            .prepare_signed_submission(job_id, &request, signed, &deployment_registry, 102)
            .unwrap();
        let exact = b"exact typed signed transaction".to_vec();
        let mut rpc = FakeRpc {
            expected_transaction: exact,
            observation: Some(observation("at1typedtransition", 200, expected)),
            broadcasts: 0,
        };
        repository.broadcast_prepared(d(1), &mut rpc, 103).unwrap();
        assert_eq!(rpc.broadcasts, 1);
        assert_eq!(
            repository
                .reconcile_submitted(d(1), &mut rpc, &deployment_registry, 104)
                .unwrap(),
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
