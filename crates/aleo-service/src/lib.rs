//! Durable product service for Aleo-native poker.
//!
//! This crate owns product admission, wallet authentication, native protocol
//! attachment verification, and coordinator persistence. Gameplay enters as
//! [`aleo_game::PreparedContinue`], which already owns exact circuit-native
//! state; no foreign game-state projection is accepted at this boundary.

pub mod auth;

use std::path::Path;

use aleo_coordinator::{
    ActorAuthorization, ActorAuthorizationVerifier, AleoExecutionRequest, AleoRpc,
    ClaimedProvingPayload, DeploymentRegistry, LeoPublicStatement, ProvedArtifact, ProvingFailure,
    ProvingPayload, RelationKind, Repository, SignedTransaction, TentativeStateArtifact,
    WorkerBinding, payload_digest,
};
use aleo_finality::{
    AleoFinalityObservation, AleoTableHead, Digest, ExpectedAleoHead, LogicalHead, ProofJob,
    ProofStatus, ProvingFence, ReconcileOutcome, TableStatus,
};
use aleo_game::{
    PreparedBettingAction, PreparedCallRoundAdvance, PreparedCheckRoundAdvance, PreparedContinue,
    PreparedFoldUncontestedTerminal, PreparedNextHand, PreparedRevealComplete,
    PreparedShowdownReady, PreparedShowdownTerminal,
};
use aleo_mental_poker::{AleoGroup, AleoProtocolContext, AleoProtocolProofBundle};
use aleo_varuna::{NativeField, hash_fee_config_native};
use borsh::BorshDeserialize;
use snarkvm_console::prelude::ToBytes;
use thiserror::Error;

pub const GAME_WITNESS_CODEC_V1: u16 = 1;
pub const GAME_STATE_CODEC_V1: u16 = 1;
pub const MAX_PROTOCOL_ATTACHMENT_BYTES: usize = 256 * 1024;

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error("invalid Aleo-native admission: {0}")]
    Invalid(String),
    #[error("coordinator: {0}")]
    Coordinator(#[from] aleo_coordinator::RepositoryError),
}

pub type Result<T> = std::result::Result<T, ServiceError>;

fn invalid(message: impl Into<String>) -> ServiceError {
    ServiceError::Invalid(message.into())
}

fn field_digest(field: NativeField) -> Result<Digest> {
    field
        .to_bytes_le()
        .map_err(|error| invalid(format!("encode field: {error}")))?
        .try_into()
        .map_err(|_| invalid("field encoding is not 32 bytes"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayExpectation {
    pub status: u8,
    pub action: u16,
    pub opening_root: Digest,
}

impl OverlayExpectation {
    pub const fn inactive() -> Self {
        Self {
            status: 0,
            action: 0,
            opening_root: [0; 32],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedAdmission {
    pub payload: ProvingPayload,
    pub state: TentativeStateArtifact,
    pub job: ProofJob,
}

/// Return the exact Leo parent statement that an actor wallet must sign.
/// Serialization to wallet bytes remains in `aleo-runtime`, so browser code
/// never reimplements Aleo plaintext encoding.
pub fn betting_action_statement(prepared: &PreparedBettingAction) -> Result<LeoPublicStatement> {
    match prepared {
        PreparedBettingAction::Continue(prepared) => leo_statement(prepared.public.fields()),
        PreparedBettingAction::CheckRoundAdvance(prepared) => {
            leo_statement(prepared.parent_fields())
        }
        PreparedBettingAction::CallRoundAdvance(prepared) => {
            leo_statement(prepared.parent_fields())
        }
        PreparedBettingAction::FoldUncontestedTerminal(prepared) => {
            leo_statement(prepared.fields().to_vec())
        }
    }
}

pub fn build_betting_action_admission(
    prepared: &PreparedBettingAction,
    deployment: &aleo_coordinator::AuthenticatedRelationDeployment,
    actor_authorization: ActorAuthorization,
    job_id: Digest,
    accepted_at: u64,
) -> Result<PreparedAdmission> {
    match prepared {
        PreparedBettingAction::Continue(prepared) => build_continue_admission(
            prepared,
            deployment,
            actor_authorization,
            job_id,
            accepted_at,
            OverlayExpectation::inactive(),
        ),
        PreparedBettingAction::CheckRoundAdvance(prepared) => build_check_round_admission(
            prepared,
            deployment,
            actor_authorization,
            job_id,
            accepted_at,
        ),
        PreparedBettingAction::CallRoundAdvance(prepared) => build_call_round_admission(
            prepared,
            deployment,
            actor_authorization,
            job_id,
            accepted_at,
        ),
        PreparedBettingAction::FoldUncontestedTerminal(prepared) => {
            build_fold_uncontested_terminal_admission(
                prepared,
                deployment,
                actor_authorization,
                job_id,
                accepted_at,
            )
        }
    }
}

/// Decode and authenticate browser-generated native protocol material before
/// it can be attached to a proof job. Both the service-issued action context
/// and the registered seat key are exact equality checks; a valid proof for a
/// different table, hand, action, command, or player is rejected.
pub fn verify_protocol_attachment(
    bytes: &[u8],
    expected_context: AleoProtocolContext,
    expected_actor_key: AleoGroup,
) -> Result<AleoProtocolProofBundle> {
    if bytes.is_empty() || bytes.len() > MAX_PROTOCOL_ATTACHMENT_BYTES {
        return Err(invalid(
            "protocol attachment length is outside the canonical bound",
        ));
    }
    let bundle = AleoProtocolProofBundle::try_from_slice(bytes)
        .map_err(|error| invalid(format!("decode protocol attachment: {error}")))?;
    if bundle.context() != expected_context {
        return Err(invalid(
            "protocol attachment context differs from the admitted action",
        ));
    }
    if bundle.actor_public_key() != Some(expected_actor_key) {
        return Err(invalid(
            "protocol attachment key differs from the canonical seat key",
        ));
    }
    if !bundle.verify() {
        return Err(invalid("protocol attachment proof is invalid"));
    }
    Ok(bundle)
}

/// Convert an already-native game transition into the exact durable
/// coordinator envelope. This step performs packaging only; all poker state
/// and statement derivation happened in `aleo-game`/`aleo-varuna`.
pub fn build_continue_admission(
    prepared: &PreparedContinue,
    deployment: &aleo_coordinator::AuthenticatedRelationDeployment,
    actor_authorization: ActorAuthorization,
    job_id: Digest,
    accepted_at: u64,
    overlay: OverlayExpectation,
) -> Result<PreparedAdmission> {
    if deployment.relation != prepared.relation
        || deployment.parent.public_input_count != prepared.relation.parent_public_input_count()
        || deployment.overlay.is_some()
        || job_id == [0; 32]
    {
        return Err(invalid(
            "deployment, relation shape, or proof-job identity is not canonical",
        ));
    }
    let fields = prepared
        .public
        .fields()
        .into_iter()
        .map(field_digest)
        .collect::<Result<Vec<_>>>()?;
    let mut statement_fields = Vec::with_capacity(fields.len() + 1);
    statement_fields.push(field_digest(NativeField::from_u64(1))?);
    statement_fields.extend(fields);
    let statement = LeoPublicStatement {
        fields: statement_fields,
    };
    let payload = ProvingPayload::new(
        prepared.relation,
        deployment.parent.clone(),
        None,
        statement,
        None,
        Some(actor_authorization),
        prepared.pre_head,
        prepared.post_head,
        GAME_WITNESS_CODEC_V1,
        prepared
            .encode_witness_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let state = TentativeStateArtifact::new(
        GAME_STATE_CODEC_V1,
        prepared.post_head,
        prepared
            .post_state
            .encode_state_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let payload_bytes = payload.encode()?;
    let rules_commitment = field_digest(prepared.post_state.global.rules_root)?;
    let fee_config_hash = field_digest(
        hash_fee_config_native(&prepared.post_state.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?,
    )?;
    let job = ProofJob {
        job_id,
        circuit_id: deployment.parent.circuit_id,
        manifest_digest: deployment.parent.manifest_digest,
        overlay_circuit_id: None,
        overlay_manifest_digest: None,
        proving_payload_digest: payload_digest(&payload_bytes),
        pre_head: prepared.pre_head,
        post_head: prepared.post_head,
        expected_aleo_head: ExpectedAleoHead {
            logical: prepared.post_head,
            rules_commitment,
            fee_config_hash,
            overlay_status: overlay.status,
            overlay_action: overlay.action,
            overlay_opening_root: overlay.opening_root,
            timeout_blocks: prepared.post_state.rules.betting_timeout_blocks,
            circuit_id: deployment.parent.circuit_id,
            manifest_digest: deployment.parent.manifest_digest,
        },
        status: ProofStatus::Accepted,
        attempts: 0,
        proving_lease: None,
        accepted_at,
        updated_at: accepted_at,
        proof_digest: None,
        aleo_transaction_id: None,
        finalized_block_height: None,
        finalized_block_hash: None,
        finalized_state_root: None,
        finalized_confirmation_depth: None,
        finalized_execution_status: None,
        error: None,
    };
    Ok(PreparedAdmission {
        payload,
        state,
        job,
    })
}

pub fn build_call_round_admission(
    prepared: &PreparedCallRoundAdvance,
    deployment: &aleo_coordinator::AuthenticatedRelationDeployment,
    actor_authorization: ActorAuthorization,
    job_id: Digest,
    accepted_at: u64,
) -> Result<PreparedAdmission> {
    let overlay_binding = deployment.overlay.clone().ok_or_else(|| {
        invalid("call round deployment is missing its authenticated overlay relation")
    })?;
    if deployment.relation != RelationKind::CallRoundAdvance
        || prepared.relation != RelationKind::CallRoundAdvance
        || deployment.parent.public_input_count
            != RelationKind::CallRoundAdvance.parent_public_input_count()
        || overlay_binding.public_input_count
            != RelationKind::CallRoundAdvance
                .overlay_public_input_count()
                .expect("call round overlay ABI")
        || job_id == [0; 32]
    {
        return Err(invalid(
            "call round deployment, relation shape, or proof-job identity is not canonical",
        ));
    }
    let statement = leo_statement(prepared.parent_fields())?;
    let overlay_statement = leo_statement(prepared.overlay_fields())?;
    let payload = ProvingPayload::new(
        prepared.relation,
        deployment.parent.clone(),
        Some(overlay_binding.clone()),
        statement,
        Some(overlay_statement),
        Some(actor_authorization),
        prepared.pre_head,
        prepared.post_head,
        GAME_WITNESS_CODEC_V1,
        prepared
            .encode_witness_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let state = TentativeStateArtifact::new(
        GAME_STATE_CODEC_V1,
        prepared.post_head,
        prepared
            .post_state
            .encode_state_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let payload_bytes = payload.encode()?;
    let rules_commitment = field_digest(prepared.post_state.global.rules_root)?;
    let fee_config_hash = field_digest(
        hash_fee_config_native(&prepared.post_state.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?,
    )?;
    let job = ProofJob {
        job_id,
        circuit_id: deployment.parent.circuit_id,
        manifest_digest: deployment.parent.manifest_digest,
        overlay_circuit_id: Some(overlay_binding.circuit_id),
        overlay_manifest_digest: Some(overlay_binding.manifest_digest),
        proving_payload_digest: payload_digest(&payload_bytes),
        pre_head: prepared.pre_head,
        post_head: prepared.post_head,
        expected_aleo_head: ExpectedAleoHead {
            logical: prepared.post_head,
            rules_commitment,
            fee_config_hash,
            overlay_status: 2,
            overlay_action: prepared.post_state.overlay.action_index,
            overlay_opening_root: field_digest(prepared.post_state.overlay.opening_root)?,
            timeout_blocks: prepared.post_state.rules.reveal_timeout_blocks,
            circuit_id: deployment.parent.circuit_id,
            manifest_digest: deployment.parent.manifest_digest,
        },
        status: ProofStatus::Accepted,
        attempts: 0,
        proving_lease: None,
        accepted_at,
        updated_at: accepted_at,
        proof_digest: None,
        aleo_transaction_id: None,
        finalized_block_height: None,
        finalized_block_hash: None,
        finalized_state_root: None,
        finalized_confirmation_depth: None,
        finalized_execution_status: None,
        error: None,
    };
    Ok(PreparedAdmission {
        payload,
        state,
        job,
    })
}

pub fn build_check_round_admission(
    prepared: &PreparedCheckRoundAdvance,
    deployment: &aleo_coordinator::AuthenticatedRelationDeployment,
    actor_authorization: ActorAuthorization,
    job_id: Digest,
    accepted_at: u64,
) -> Result<PreparedAdmission> {
    let overlay_binding = deployment.overlay.clone().ok_or_else(|| {
        invalid("check round deployment is missing its authenticated overlay relation")
    })?;
    if deployment.relation != RelationKind::CheckRoundAdvance
        || prepared.relation != RelationKind::CheckRoundAdvance
        || deployment.parent.public_input_count
            != RelationKind::CheckRoundAdvance.parent_public_input_count()
        || overlay_binding.public_input_count
            != RelationKind::CheckRoundAdvance
                .overlay_public_input_count()
                .expect("check round overlay ABI")
        || job_id == [0; 32]
    {
        return Err(invalid(
            "check round deployment, relation shape, or proof-job identity is not canonical",
        ));
    }
    let payload = ProvingPayload::new(
        prepared.relation,
        deployment.parent.clone(),
        Some(overlay_binding.clone()),
        leo_statement(prepared.parent_fields())?,
        Some(leo_statement(prepared.overlay_fields())?),
        Some(actor_authorization),
        prepared.pre_head,
        prepared.post_head,
        GAME_WITNESS_CODEC_V1,
        prepared
            .encode_witness_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let state = TentativeStateArtifact::new(
        GAME_STATE_CODEC_V1,
        prepared.post_head,
        prepared
            .post_state
            .encode_state_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let payload_bytes = payload.encode()?;
    let rules_commitment = field_digest(prepared.post_state.global.rules_root)?;
    let fee_config_hash = field_digest(
        hash_fee_config_native(&prepared.post_state.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?,
    )?;
    let job = ProofJob {
        job_id,
        circuit_id: deployment.parent.circuit_id,
        manifest_digest: deployment.parent.manifest_digest,
        overlay_circuit_id: Some(overlay_binding.circuit_id),
        overlay_manifest_digest: Some(overlay_binding.manifest_digest),
        proving_payload_digest: payload_digest(&payload_bytes),
        pre_head: prepared.pre_head,
        post_head: prepared.post_head,
        expected_aleo_head: ExpectedAleoHead {
            logical: prepared.post_head,
            rules_commitment,
            fee_config_hash,
            overlay_status: 2,
            overlay_action: prepared.post_state.overlay.action_index,
            overlay_opening_root: field_digest(prepared.post_state.overlay.opening_root)?,
            timeout_blocks: prepared.post_state.rules.reveal_timeout_blocks,
            circuit_id: deployment.parent.circuit_id,
            manifest_digest: deployment.parent.manifest_digest,
        },
        status: ProofStatus::Accepted,
        attempts: 0,
        proving_lease: None,
        accepted_at,
        updated_at: accepted_at,
        proof_digest: None,
        aleo_transaction_id: None,
        finalized_block_height: None,
        finalized_block_hash: None,
        finalized_state_root: None,
        finalized_confirmation_depth: None,
        finalized_execution_status: None,
        error: None,
    };
    Ok(PreparedAdmission {
        payload,
        state,
        job,
    })
}

pub fn build_reveal_complete_admission(
    prepared: &PreparedRevealComplete,
    deployment: &aleo_coordinator::AuthenticatedRelationDeployment,
    job_id: Digest,
    accepted_at: u64,
) -> Result<PreparedAdmission> {
    if deployment.relation != RelationKind::RevealComplete
        || prepared.relation != RelationKind::RevealComplete
        || deployment.parent.public_input_count
            != RelationKind::RevealComplete.parent_public_input_count()
        || deployment.overlay.is_some()
        || job_id == [0; 32]
    {
        return Err(invalid(
            "reveal-complete deployment, relation shape, or proof-job identity is not canonical",
        ));
    }
    let payload = ProvingPayload::new(
        prepared.relation,
        deployment.parent.clone(),
        None,
        leo_statement(prepared.fields().to_vec())?,
        None,
        None,
        prepared.pre_head,
        prepared.post_head,
        GAME_WITNESS_CODEC_V1,
        prepared
            .encode_witness_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let state = TentativeStateArtifact::new(
        GAME_STATE_CODEC_V1,
        prepared.post_head,
        prepared
            .post_state
            .encode_state_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let payload_bytes = payload.encode()?;
    let rules_commitment = field_digest(prepared.post_state.global.rules_root)?;
    let fee_config_hash = field_digest(
        hash_fee_config_native(&prepared.post_state.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?,
    )?;
    let job = ProofJob {
        job_id,
        circuit_id: deployment.parent.circuit_id,
        manifest_digest: deployment.parent.manifest_digest,
        overlay_circuit_id: None,
        overlay_manifest_digest: None,
        proving_payload_digest: payload_digest(&payload_bytes),
        pre_head: prepared.pre_head,
        post_head: prepared.post_head,
        expected_aleo_head: ExpectedAleoHead {
            logical: prepared.post_head,
            rules_commitment,
            fee_config_hash,
            overlay_status: 2,
            overlay_action: prepared.post_state.overlay.action_index,
            overlay_opening_root: field_digest(prepared.post_state.overlay.opening_root)?,
            timeout_blocks: prepared.post_state.rules.betting_timeout_blocks,
            circuit_id: deployment.parent.circuit_id,
            manifest_digest: deployment.parent.manifest_digest,
        },
        status: ProofStatus::Accepted,
        attempts: 0,
        proving_lease: None,
        accepted_at,
        updated_at: accepted_at,
        proof_digest: None,
        aleo_transaction_id: None,
        finalized_block_height: None,
        finalized_block_hash: None,
        finalized_state_root: None,
        finalized_confirmation_depth: None,
        finalized_execution_status: None,
        error: None,
    };
    Ok(PreparedAdmission {
        payload,
        state,
        job,
    })
}

pub fn build_showdown_ready_admission(
    prepared: &PreparedShowdownReady,
    deployment: &aleo_coordinator::AuthenticatedRelationDeployment,
    job_id: Digest,
    accepted_at: u64,
) -> Result<PreparedAdmission> {
    if deployment.relation != prepared.relation
        || !matches!(
            prepared.relation,
            RelationKind::ShowdownReady | RelationKind::ShowdownReadyRit
        )
        || deployment.parent.public_input_count != prepared.relation.parent_public_input_count()
        || deployment.overlay.is_some()
        || job_id == [0; 32]
    {
        return Err(invalid(
            "showdown READY deployment, relation shape, or proof-job identity is not canonical",
        ));
    }
    let payload = ProvingPayload::new(
        prepared.relation,
        deployment.parent.clone(),
        None,
        leo_statement(prepared.fields().to_vec())?,
        None,
        None,
        prepared.pre_head,
        prepared.post_head,
        GAME_WITNESS_CODEC_V1,
        prepared
            .encode_witness_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let state = TentativeStateArtifact::new(
        GAME_STATE_CODEC_V1,
        prepared.post_head,
        prepared
            .post_state
            .encode_state_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let payload_bytes = payload.encode()?;
    let rules_commitment = field_digest(prepared.post_state.global.rules_root)?;
    let fee_config_hash = field_digest(
        hash_fee_config_native(&prepared.post_state.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?,
    )?;
    let job = ProofJob {
        job_id,
        circuit_id: deployment.parent.circuit_id,
        manifest_digest: deployment.parent.manifest_digest,
        overlay_circuit_id: None,
        overlay_manifest_digest: None,
        proving_payload_digest: payload_digest(&payload_bytes),
        pre_head: prepared.pre_head,
        post_head: prepared.post_head,
        expected_aleo_head: ExpectedAleoHead {
            logical: prepared.post_head,
            rules_commitment,
            fee_config_hash,
            overlay_status: 2,
            overlay_action: prepared.post_state.ready.action_index,
            overlay_opening_root: field_digest(prepared.post_state.ready.opening_root)?,
            timeout_blocks: prepared.post_state.rules.reveal_timeout_blocks,
            circuit_id: deployment.parent.circuit_id,
            manifest_digest: deployment.parent.manifest_digest,
        },
        status: ProofStatus::Accepted,
        attempts: 0,
        proving_lease: None,
        accepted_at,
        updated_at: accepted_at,
        proof_digest: None,
        aleo_transaction_id: None,
        finalized_block_height: None,
        finalized_block_hash: None,
        finalized_state_root: None,
        finalized_confirmation_depth: None,
        finalized_execution_status: None,
        error: None,
    };
    Ok(PreparedAdmission {
        payload,
        state,
        job,
    })
}

pub fn build_fold_uncontested_terminal_admission(
    prepared: &PreparedFoldUncontestedTerminal,
    deployment: &aleo_coordinator::AuthenticatedRelationDeployment,
    actor_authorization: ActorAuthorization,
    job_id: Digest,
    accepted_at: u64,
) -> Result<PreparedAdmission> {
    if deployment.relation != RelationKind::FoldUncontestedTerminal
        || prepared.relation != RelationKind::FoldUncontestedTerminal
        || deployment.parent.public_input_count
            != RelationKind::FoldUncontestedTerminal.parent_public_input_count()
        || deployment.overlay.is_some()
        || job_id == [0; 32]
    {
        return Err(invalid(
            "fold terminal deployment, relation shape, or proof-job identity is not canonical",
        ));
    }
    let payload = ProvingPayload::new(
        prepared.relation,
        deployment.parent.clone(),
        None,
        leo_statement(prepared.fields().to_vec())?,
        None,
        Some(actor_authorization),
        prepared.pre_head,
        prepared.post_head,
        GAME_WITNESS_CODEC_V1,
        prepared
            .encode_witness_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let state = TentativeStateArtifact::new(
        GAME_STATE_CODEC_V1,
        prepared.post_head,
        prepared
            .post_state
            .encode_state_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let payload_bytes = payload.encode()?;
    let rules_commitment = field_digest(prepared.post_state.global.rules_root)?;
    let fee_config_hash = field_digest(
        hash_fee_config_native(&prepared.post_state.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?,
    )?;
    let job = ProofJob {
        job_id,
        circuit_id: deployment.parent.circuit_id,
        manifest_digest: deployment.parent.manifest_digest,
        overlay_circuit_id: None,
        overlay_manifest_digest: None,
        proving_payload_digest: payload_digest(&payload_bytes),
        pre_head: prepared.pre_head,
        post_head: prepared.post_head,
        expected_aleo_head: ExpectedAleoHead {
            logical: prepared.post_head,
            rules_commitment,
            fee_config_hash,
            overlay_status: 0,
            overlay_action: 0,
            overlay_opening_root: [0; 32],
            timeout_blocks: prepared.public.timeout_blocks,
            circuit_id: deployment.parent.circuit_id,
            manifest_digest: deployment.parent.manifest_digest,
        },
        status: ProofStatus::Accepted,
        attempts: 0,
        proving_lease: None,
        accepted_at,
        updated_at: accepted_at,
        proof_digest: None,
        aleo_transaction_id: None,
        finalized_block_height: None,
        finalized_block_hash: None,
        finalized_state_root: None,
        finalized_confirmation_depth: None,
        finalized_execution_status: None,
        error: None,
    };
    Ok(PreparedAdmission {
        payload,
        state,
        job,
    })
}

pub fn build_showdown_terminal_admission(
    prepared: &PreparedShowdownTerminal,
    deployment: &aleo_coordinator::AuthenticatedRelationDeployment,
    job_id: Digest,
    accepted_at: u64,
) -> Result<PreparedAdmission> {
    if deployment.relation != prepared.relation
        || !matches!(
            prepared.relation,
            RelationKind::ShowdownTerminal | RelationKind::ShowdownTerminalRit
        )
        || deployment.parent.public_input_count != prepared.relation.parent_public_input_count()
        || deployment.overlay.is_some()
        || job_id == [0; 32]
    {
        return Err(invalid(
            "showdown terminal deployment, relation shape, or proof-job identity is not canonical",
        ));
    }
    let payload = ProvingPayload::new(
        prepared.relation,
        deployment.parent.clone(),
        None,
        leo_statement(prepared.fields().to_vec())?,
        None,
        None,
        prepared.pre_head,
        prepared.post_head,
        GAME_WITNESS_CODEC_V1,
        prepared
            .encode_witness_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let state = TentativeStateArtifact::new(
        GAME_STATE_CODEC_V1,
        prepared.post_head,
        prepared
            .post_state
            .encode_state_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let payload_bytes = payload.encode()?;
    let rules_commitment = field_digest(prepared.post_state.global.rules_root)?;
    let fee_config_hash = field_digest(
        hash_fee_config_native(&prepared.post_state.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?,
    )?;
    let job = ProofJob {
        job_id,
        circuit_id: deployment.parent.circuit_id,
        manifest_digest: deployment.parent.manifest_digest,
        overlay_circuit_id: None,
        overlay_manifest_digest: None,
        proving_payload_digest: payload_digest(&payload_bytes),
        pre_head: prepared.pre_head,
        post_head: prepared.post_head,
        expected_aleo_head: ExpectedAleoHead {
            logical: prepared.post_head,
            rules_commitment,
            fee_config_hash,
            overlay_status: 0,
            overlay_action: 0,
            overlay_opening_root: [0; 32],
            timeout_blocks: prepared.public.timeout_blocks,
            circuit_id: deployment.parent.circuit_id,
            manifest_digest: deployment.parent.manifest_digest,
        },
        status: ProofStatus::Accepted,
        attempts: 0,
        proving_lease: None,
        accepted_at,
        updated_at: accepted_at,
        proof_digest: None,
        aleo_transaction_id: None,
        finalized_block_height: None,
        finalized_block_hash: None,
        finalized_state_root: None,
        finalized_confirmation_depth: None,
        finalized_execution_status: None,
        error: None,
    };
    Ok(PreparedAdmission {
        payload,
        state,
        job,
    })
}

pub fn build_next_hand_admission(
    prepared: &PreparedNextHand,
    deployment: &aleo_coordinator::AuthenticatedRelationDeployment,
    job_id: Digest,
    accepted_at: u64,
) -> Result<PreparedAdmission> {
    if deployment.relation != RelationKind::NextHand
        || prepared.relation != RelationKind::NextHand
        || deployment.parent.public_input_count
            != RelationKind::NextHand.parent_public_input_count()
        || deployment.overlay.is_some()
        || job_id == [0; 32]
    {
        return Err(invalid(
            "next-hand deployment, relation shape, or proof-job identity is not canonical",
        ));
    }
    let payload = ProvingPayload::new(
        prepared.relation,
        deployment.parent.clone(),
        None,
        leo_statement(prepared.fields().to_vec())?,
        None,
        None,
        prepared.pre_head,
        prepared.post_head,
        GAME_WITNESS_CODEC_V1,
        prepared
            .encode_witness_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let state = TentativeStateArtifact::new(
        GAME_STATE_CODEC_V1,
        prepared.post_head,
        prepared
            .post_state
            .encode_state_v1()
            .map_err(|error| invalid(error.to_string()))?,
    )?;
    let payload_bytes = payload.encode()?;
    let rules_commitment = field_digest(prepared.post_state.global.rules_root)?;
    let fee_config_hash = field_digest(
        hash_fee_config_native(&prepared.post_state.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?,
    )?;
    let job = ProofJob {
        job_id,
        circuit_id: deployment.parent.circuit_id,
        manifest_digest: deployment.parent.manifest_digest,
        overlay_circuit_id: None,
        overlay_manifest_digest: None,
        proving_payload_digest: payload_digest(&payload_bytes),
        pre_head: prepared.pre_head,
        post_head: prepared.post_head,
        expected_aleo_head: ExpectedAleoHead {
            logical: prepared.post_head,
            rules_commitment,
            fee_config_hash,
            overlay_status: 1,
            overlay_action: prepared.post_state.overlay.action_index,
            overlay_opening_root: field_digest(prepared.post_state.overlay.opening_root)?,
            timeout_blocks: prepared.post_state.rules.betting_timeout_blocks,
            circuit_id: deployment.parent.circuit_id,
            manifest_digest: deployment.parent.manifest_digest,
        },
        status: ProofStatus::Accepted,
        attempts: 0,
        proving_lease: None,
        accepted_at,
        updated_at: accepted_at,
        proof_digest: None,
        aleo_transaction_id: None,
        finalized_block_height: None,
        finalized_block_hash: None,
        finalized_state_root: None,
        finalized_confirmation_depth: None,
        finalized_execution_status: None,
        error: None,
    };
    Ok(PreparedAdmission {
        payload,
        state,
        job,
    })
}

fn leo_statement(fields: Vec<NativeField>) -> Result<LeoPublicStatement> {
    let mut statement_fields = Vec::with_capacity(fields.len() + 1);
    statement_fields.push(field_digest(NativeField::from_u64(1))?);
    statement_fields.extend(
        fields
            .into_iter()
            .map(field_digest)
            .collect::<Result<Vec<_>>>()?,
    );
    Ok(LeoPublicStatement {
        fields: statement_fields,
    })
}

pub struct CoordinatorService<R> {
    repository: Repository,
    deployments: R,
}

impl<R: DeploymentRegistry> CoordinatorService<R> {
    pub fn open(root: impl AsRef<Path>, deployments: R) -> Result<Self> {
        Ok(Self {
            repository: Repository::open(root)?,
            deployments,
        })
    }

    /// Claim one durable job for a long-lived proving worker without keeping
    /// the coordinator locked while the expensive Varuna proof is generated.
    pub fn claim_for_prover(
        &mut self,
        binding: WorkerBinding,
        now: u64,
        retry_base_seconds: u64,
        retry_max_seconds: u64,
    ) -> Result<Option<(Digest, ClaimedProvingPayload)>> {
        self.repository.expire_proving_leases(now)?;
        let Some(job_id) =
            self.repository
                .next_for_worker(binding, now, retry_base_seconds, retry_max_seconds)
        else {
            return Ok(None);
        };
        let claimed = self.repository.claim_for_worker(binding, job_id, now)?;
        Ok(Some((job_id, claimed)))
    }

    /// Persist a proof result produced outside the coordinator critical
    /// section. The durable lease fence rejects stale worker results.
    pub fn complete_prover(
        &mut self,
        job_id: Digest,
        fence: &ProvingFence,
        outcome: std::result::Result<ProvedArtifact, ProvingFailure>,
        now: u64,
    ) -> Result<()> {
        match outcome {
            Ok(artifact) => {
                self.repository
                    .record_proved(job_id, fence, &artifact, now)?;
            }
            Err(ProvingFailure::Retryable(error)) => {
                self.repository
                    .record_retryable_failure(job_id, fence, error, now)?;
            }
            Err(ProvingFailure::Permanent(error)) => {
                self.repository
                    .record_permanent_failure(job_id, fence, error, now)?;
            }
        }
        Ok(())
    }

    pub fn admit_continue<V: ActorAuthorizationVerifier>(
        &mut self,
        prepared: PreparedAdmission,
        verifier: &V,
    ) -> Result<()> {
        self.repository.admit_typed(
            prepared.job,
            &prepared.payload,
            &prepared.state,
            &self.deployments,
            verifier,
        )?;
        Ok(())
    }

    pub fn admit_confirmed<V: ActorAuthorizationVerifier>(
        &mut self,
        prepared: PreparedAdmission,
        verifier: &V,
        observed_head: AleoTableHead,
        observed_finalized_height: u32,
    ) -> Result<()> {
        self.repository.admit_confirmed_typed(
            prepared.job,
            &prepared.payload,
            &prepared.state,
            &self.deployments,
            verifier,
            observed_head,
            observed_finalized_height,
        )?;
        Ok(())
    }

    pub fn job(&self, job_id: Digest) -> Option<ProofJob> {
        self.repository.finality().job(job_id).cloned()
    }

    pub fn table_status(&self, table_id: Digest) -> Result<TableStatus> {
        Ok(self.repository.table_status(table_id)?)
    }

    pub fn job_for_post_head(&self, table_id: Digest, post_head: LogicalHead) -> Option<ProofJob> {
        self.repository
            .finality()
            .job_for_post_head(table_id, post_head)
            .cloned()
    }

    pub fn tentative_state(&self, job_id: Digest) -> Result<TentativeStateArtifact> {
        Ok(self.repository.tentative_state(job_id)?)
    }

    pub fn proving_payload(&self, job_id: Digest) -> Result<ProvingPayload> {
        Ok(self.repository.typed_payload(job_id)?)
    }

    pub fn register_table(&mut self, head: AleoTableHead) -> Result<()> {
        if let Some(existing) = self.repository.finality().table(head.logical.table_id) {
            if existing.confirmed_head == head && existing.tentative_head == head.logical {
                return Ok(());
            }
            return Err(invalid(
                "coordinator already contains a different table genesis",
            ));
        }
        self.repository.register_table(head)?;
        Ok(())
    }

    pub fn next_execution_request(&self) -> Result<Option<(Digest, AleoExecutionRequest)>> {
        Ok(self.repository.next_execution_request(&self.deployments)?)
    }

    pub fn execution_request(&self, job_id: Digest) -> Result<AleoExecutionRequest> {
        Ok(self
            .repository
            .execution_request(job_id, &self.deployments)?)
    }

    pub fn prepare_signed_submission(
        &mut self,
        job_id: Digest,
        request: &AleoExecutionRequest,
        transaction: SignedTransaction,
        now: u64,
    ) -> Result<()> {
        self.repository.prepare_signed_submission(
            job_id,
            request,
            transaction,
            &self.deployments,
            now,
        )?;
        Ok(())
    }

    pub fn prepared_job_ids(&self) -> Vec<Digest> {
        self.repository.prepared_job_ids()
    }

    pub fn submitted_job_ids(&self) -> Vec<Digest> {
        self.repository.submitted_job_ids()
    }

    pub fn prepared_transaction(&self, job_id: Digest) -> Result<Vec<u8>> {
        Ok(self.repository.prepared_transaction(job_id)?)
    }

    pub fn record_broadcast_result(
        &mut self,
        job_id: Digest,
        error: Option<String>,
        now: u64,
    ) -> Result<()> {
        self.repository
            .record_broadcast_attempt(job_id, error.clone(), now)?;
        if error.is_none() {
            self.repository.record_submitted(job_id, now)?;
        }
        Ok(())
    }

    pub fn reconcile_submitted<A: AleoRpc>(
        &mut self,
        job_id: Digest,
        rpc: &mut A,
        now: u64,
    ) -> Result<Option<ReconcileOutcome>> {
        Ok(self
            .repository
            .reconcile_submitted(job_id, rpc, &self.deployments, now)?)
    }

    pub fn reconcile_observation(
        &mut self,
        job_id: Digest,
        observation: &AleoFinalityObservation,
        now: u64,
    ) -> Result<ReconcileOutcome> {
        Ok(self
            .repository
            .reconcile_finalized(job_id, observation, now)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aleo_coordinator::{
        AleoExecutionArgumentKind, AuthenticatedRelationDeployment, AuthorityPolicy, EffectKind,
        FinalityPolicy, RelationBinding, RelationKind,
    };
    use aleo_game::{BettingAction, BettingTableState, RevealTableState};
    use aleo_mental_poker::{AleoField, AleoProtocolPlayer};
    use aleo_varuna::{
        BettingGlobal, BettingLifecycle, BettingRules, FeeConfig, MAX_SEATS, NativeField,
        RevealLifecycle, RoundOverlayState, SeatOpening, call_round_advance_circuit_id,
        call_round_advance_overlay_circuit_id, check_continue_circuit_id,
        fold_uncontested_terminal_circuit_id,
        incremental_state::{
            compose_state_root_native, compute_full_seat_root_native, hash_bet_vector_native,
            hash_reveal_global_native, hash_rules_native,
        },
        next_hand_circuit_id, reveal_complete_circuit_id, showdown_ready_circuit_id,
        showdown_terminal_circuit_id,
    };
    use rand_core::OsRng;

    fn empty_seat() -> SeatOpening {
        SeatOpening {
            address_commitment: NativeField::from_u64(0),
            key_commitment: NativeField::from_u64(0),
            stack: 0,
            bet: 0,
            total_bet: 0,
            pending_addon: 0,
            status: 0,
            folded: false,
            all_in: false,
            occupied: false,
        }
    }

    fn prepared() -> PreparedContinue {
        let table = NativeField::from_u64(100);
        let deck = std::array::from_fn(|index| index as u8);
        let lineage = NativeField::from_u64(109);
        let opening =
            aleo_varuna::deck_opening_root_native(table, 7, 0b111, lineage, &deck).unwrap();
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(101),
        };
        let mut seats = [empty_seat(); MAX_SEATS];
        for (index, seat) in seats.iter_mut().take(3).enumerate() {
            *seat = SeatOpening {
                address_commitment: NativeField::from_u64(200 + index as u64),
                key_commitment: NativeField::from_u64(300 + index as u64),
                stack: 95,
                bet: 5,
                total_bet: 5,
                pending_addon: 0,
                status: 2,
                folded: false,
                all_in: false,
                occupied: true,
            };
        }
        let global = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 7,
            call_seq: 4,
            street: 2,
            current_turn: 0,
            seat_capacity: 3,
            button: 2,
            acted_mask: 0,
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask: 0b111,
            matched_mask: 0b111,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 5,
            min_raise: 5,
            pot: 15,
            chip_pool: 300,
            reveal_phase: 0,
            community_cards_count: 0,
            cards_dealt: 6,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(102),
        };
        BettingTableState {
            rules,
            global,
            seats,
            bets: [5, 5, 5, 0, 0, 0, 0, 0, 0],
            lifecycle: BettingLifecycle {
                table_id: table,
                hand_id: 7,
                call_seq: 4,
                street: 2,
                current_turn: 0,
                deadline_subject: 0,
                timeout_blocks: 10,
                time_bank_root: NativeField::from_u64(103),
            },
            fee_config: FeeConfig {
                rake_bps: 0,
                rake_cap: 100,
                operator_share_bps: 0,
                operator_recipient: NativeField::from_u64(104),
                protocol_recipient: NativeField::from_u64(105),
            },
            overlay: RoundOverlayState {
                opening_root: opening,
                economic_state_root: NativeField::from_u64(108),
                table_id: table,
                hand_id: 7,
                action_index: 1,
                phase: 1,
                participant_mask: 0b111,
                shuffle_mask: 0b111,
                deck_lineage_root: lineage,
                reveal_schedule_root: aleo_varuna::round_deal_schedule_root_native(
                    table, 7, 0b111, opening, lineage,
                )
                .unwrap(),
            },
            transition_commitment: NativeField::from_u64(107),
        }
        .prepare_continue(BettingAction::Check, NativeField::from_u64(500))
        .unwrap()
    }

    fn river_state() -> RevealTableState {
        let table = NativeField::from_u64(800);
        let deck = std::array::from_fn(|index| index as u8);
        let lineage = NativeField::from_u64(809);
        let opening =
            aleo_varuna::deck_opening_root_native(table, 12, 0b111, lineage, &deck).unwrap();
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(801),
        };
        let mut seats = [empty_seat(); MAX_SEATS];
        for (index, seat) in seats.iter_mut().take(3).enumerate() {
            *seat = SeatOpening {
                address_commitment: NativeField::from_u64(820 + index as u64),
                key_commitment: NativeField::from_u64(830 + index as u64),
                stack: 95,
                bet: 0,
                total_bet: 5,
                pending_addon: 0,
                status: 2,
                folded: false,
                all_in: false,
                occupied: true,
            };
        }
        let global = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 12,
            call_seq: 30,
            street: 5,
            current_turn: u8::MAX,
            seat_capacity: 3,
            button: 2,
            acted_mask: 0b111,
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask: 0b111,
            matched_mask: 0,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 0,
            min_raise: 0,
            pot: 15,
            chip_pool: 300,
            reveal_phase: 5,
            community_cards_count: 5,
            cards_dealt: 11,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(802),
        };
        let state_root = compose_state_root_native(
            hash_reveal_global_native(&global).unwrap(),
            compute_full_seat_root_native(&seats, 3).unwrap(),
            hash_bet_vector_native(3, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        let overlay = RoundOverlayState {
            opening_root: opening,
            economic_state_root: state_root,
            table_id: table,
            hand_id: 12,
            action_index: 9,
            phase: 2,
            participant_mask: 0b111,
            shuffle_mask: 0b111,
            deck_lineage_root: lineage,
            reveal_schedule_root: aleo_varuna::round_deal_schedule_root_native(
                table, 12, 0b111, opening, lineage,
            )
            .unwrap(),
        };
        RevealTableState {
            rules,
            global,
            seats,
            lifecycle: RevealLifecycle {
                table_id: table,
                hand_id: 12,
                call_seq: 30,
                phase: 5,
                action_index: 9,
                timeout_blocks: 20,
                overlay_root: overlay.digest(3).unwrap(),
            },
            fee_config: FeeConfig {
                rake_bps: 0,
                rake_cap: 100,
                operator_share_bps: 0,
                operator_recipient: NativeField::from_u64(804),
                protocol_recipient: NativeField::from_u64(805),
            },
            overlay,
            transition_commitment: NativeField::from_u64(807),
        }
    }

    fn deployment(
        relation: RelationKind,
        circuit_id: NativeField,
        function: &str,
    ) -> AuthenticatedRelationDeployment {
        AuthenticatedRelationDeployment {
            relation,
            parent: RelationBinding {
                circuit_id: field_digest(circuit_id).unwrap(),
                manifest_digest: field_digest(NativeField::from_u64(500)).unwrap(),
                public_input_count: relation.parent_public_input_count(),
            },
            overlay: None,
            leo_program: "zgame_poker_betting_v1.aleo".into(),
            leo_function: function.into(),
            effect_kind: relation.effect_kind(),
            authority_policy: relation.authority_policy(),
            finality_policy: relation.finality_policy(),
            actor_statement_index: relation.actor_statement_index(),
            execution_argument_kinds: relation.execution_argument_kinds().to_vec(),
            artifact_digest: field_digest(NativeField::from_u64(501)).unwrap(),
        }
    }

    #[test]
    fn native_game_transition_packages_as_typed_coordinator_admission() {
        let prepared = prepared();
        let deployment = AuthenticatedRelationDeployment {
            relation: RelationKind::CheckContinue,
            parent: RelationBinding {
                circuit_id: field_digest(check_continue_circuit_id()).unwrap(),
                manifest_digest: field_digest(NativeField::from_u64(500)).unwrap(),
                public_input_count: 21,
            },
            overlay: None,
            leo_program: "zgame_poker_betting_v1.aleo".into(),
            leo_function: "apply_check_continue_v1".into(),
            effect_kind: EffectKind::Continue,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: Some(15),
            execution_argument_kinds: vec![
                AleoExecutionArgumentKind::ParentStatement,
                AleoExecutionArgumentKind::ParentProof,
                AleoExecutionArgumentKind::ActorSignature,
                AleoExecutionArgumentKind::ActorAddress,
            ],
            artifact_digest: field_digest(NativeField::from_u64(501)).unwrap(),
        };
        let admission = build_continue_admission(
            &prepared,
            &deployment,
            ActorAuthorization {
                address: "aleo1testactor".into(),
                address_field: field_digest(NativeField::from_u64(200)).unwrap(),
                signature: "sign1testactorsignature".into(),
            },
            field_digest(NativeField::from_u64(700)).unwrap(),
            1,
            OverlayExpectation::inactive(),
        )
        .unwrap();
        assert_eq!(admission.payload.relation, RelationKind::CheckContinue);
        assert_eq!(admission.job.post_head, prepared.post_head);
        assert_eq!(admission.state.head, prepared.post_head);
        assert!(!admission.payload.witness.is_empty());
        assert!(!admission.state.bytes.is_empty());
    }

    #[test]
    fn actor_signed_uncontested_fold_packages_as_confirmed_terminal() {
        let mut state = prepared().post_state;
        state.global.live_mask = 0b110;
        state.global.active_mask = 0b110;
        state.global.matched_mask = 0b110;
        state.global.pot = 0;
        state.seats[0].folded = true;
        let prepared = state
            .prepare_action(BettingAction::Fold, NativeField::from_u64(500))
            .unwrap();
        let deployment = deployment(
            RelationKind::FoldUncontestedTerminal,
            fold_uncontested_terminal_circuit_id(),
            "apply_fold_uncontested_terminal_v1",
        );
        let admission = build_betting_action_admission(
            &prepared,
            &deployment,
            ActorAuthorization {
                address: "aleo1testactor".into(),
                address_field: field_digest(NativeField::from_u64(201)).unwrap(),
                signature: "sign1testactorsignature".into(),
            },
            field_digest(NativeField::from_u64(799)).unwrap(),
            9,
        )
        .unwrap();
        assert_eq!(
            admission.payload.relation,
            RelationKind::FoldUncontestedTerminal
        );
        assert_eq!(
            admission.payload.relation.finality_policy(),
            FinalityPolicy::ConfirmedOnly(aleo_finality::ConfirmedOperation::TerminalSettlement)
        );
        assert!(admission.payload.actor_authorization.is_some());
        assert_eq!(admission.job.expected_aleo_head.overlay_status, 0);
        assert_eq!(admission.state.head, admission.job.post_head);
    }

    #[test]
    fn closing_call_packages_both_native_relations_and_reveal_state() {
        let mut state = prepared().post_state;
        state.global.current_turn = 2;
        state.global.acted_mask = 0b011;
        state.global.matched_mask = 0b011;
        state.global.pot = 0;
        state.seats[2].stack = 100;
        state.seats[2].bet = 0;
        state.seats[2].total_bet = 0;
        state.bets[2] = 0;
        state.lifecycle.current_turn = 2;
        state.lifecycle.deadline_subject = 2;
        let prepared = state
            .prepare_call_round_advance(NativeField::from_u64(500))
            .unwrap();
        let manifest = field_digest(NativeField::from_u64(500)).unwrap();
        let deployment = AuthenticatedRelationDeployment {
            relation: RelationKind::CallRoundAdvance,
            parent: RelationBinding {
                circuit_id: field_digest(call_round_advance_circuit_id()).unwrap(),
                manifest_digest: manifest,
                public_input_count: 26,
            },
            overlay: Some(RelationBinding {
                circuit_id: field_digest(call_round_advance_overlay_circuit_id()).unwrap(),
                manifest_digest: manifest,
                public_input_count: 19,
            }),
            leo_program: "zgame_poker_betting_v1.aleo".into(),
            leo_function: "apply_call_round_advance_v1".into(),
            effect_kind: EffectKind::RoundAdvance,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: Some(15),
            execution_argument_kinds: vec![
                AleoExecutionArgumentKind::ParentStatement,
                AleoExecutionArgumentKind::ParentProof,
                AleoExecutionArgumentKind::OverlayStatement,
                AleoExecutionArgumentKind::OverlayProof,
                AleoExecutionArgumentKind::ActorSignature,
                AleoExecutionArgumentKind::ActorAddress,
            ],
            artifact_digest: field_digest(NativeField::from_u64(501)).unwrap(),
        };
        let admission = build_call_round_admission(
            &prepared,
            &deployment,
            ActorAuthorization {
                address: "aleo1testactor".into(),
                address_field: field_digest(NativeField::from_u64(202)).unwrap(),
                signature: "sign1testactorsignature".into(),
            },
            field_digest(NativeField::from_u64(701)).unwrap(),
            2,
        )
        .unwrap();
        assert_eq!(admission.payload.relation, RelationKind::CallRoundAdvance);
        assert!(admission.payload.overlay.is_some());
        assert!(admission.payload.overlay_statement.is_some());
        assert_eq!(
            admission.job.overlay_circuit_id,
            Some(deployment.overlay.unwrap().circuit_id)
        );
        assert_eq!(admission.job.expected_aleo_head.overlay_status, 2);
        assert_eq!(
            admission.job.expected_aleo_head.overlay_action,
            prepared.post_state.overlay.action_index
        );
        assert_eq!(admission.state.head, prepared.post_head);

        let reveal_prepared = prepared
            .post_state
            .prepare_reveal_complete(
                std::array::from_fn(|index| index as u8),
                NativeField::from_u64(500),
            )
            .unwrap();
        let reveal_deployment = AuthenticatedRelationDeployment {
            relation: RelationKind::RevealComplete,
            parent: RelationBinding {
                circuit_id: field_digest(reveal_complete_circuit_id()).unwrap(),
                manifest_digest: manifest,
                public_input_count: 25,
            },
            overlay: None,
            leo_program: "zgame_poker_betting_v1.aleo".into(),
            leo_function: "apply_reveal_complete_v1".into(),
            effect_kind: EffectKind::Continue,
            authority_policy: AuthorityPolicy::Permissionless,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: None,
            execution_argument_kinds: vec![
                AleoExecutionArgumentKind::ParentStatement,
                AleoExecutionArgumentKind::ParentProof,
            ],
            artifact_digest: field_digest(NativeField::from_u64(501)).unwrap(),
        };
        let reveal_admission = build_reveal_complete_admission(
            &reveal_prepared,
            &reveal_deployment,
            field_digest(NativeField::from_u64(702)).unwrap(),
            3,
        )
        .unwrap();
        assert_eq!(
            reveal_admission.payload.relation,
            RelationKind::RevealComplete
        );
        assert!(reveal_admission.payload.actor_authorization.is_none());
        assert_eq!(reveal_admission.job.expected_aleo_head.overlay_status, 2);
        assert_eq!(
            reveal_admission.job.expected_aleo_head.timeout_blocks,
            reveal_prepared.post_state.rules.betting_timeout_blocks
        );
        assert_eq!(reveal_admission.state.head, reveal_prepared.post_head);
    }

    #[test]
    fn showdown_ready_terminal_and_next_hand_package_without_host_state() {
        let manifest = NativeField::from_u64(500);
        let deck = std::array::from_fn(|index| index as u8);
        let ready = river_state()
            .prepare_showdown_ready(deck, manifest)
            .unwrap();
        let ready_admission = build_showdown_ready_admission(
            &ready,
            &deployment(
                RelationKind::ShowdownReady,
                showdown_ready_circuit_id(),
                "apply_showdown_ready_v1",
            ),
            field_digest(NativeField::from_u64(710)).unwrap(),
            10,
        )
        .unwrap();
        assert_eq!(ready_admission.state.head, ready.post_head);
        assert_eq!(ready_admission.job.expected_aleo_head.overlay_action, 10);

        let terminal = ready
            .post_state
            .prepare_showdown_terminal(manifest)
            .unwrap();
        let terminal_admission = build_showdown_terminal_admission(
            &terminal,
            &deployment(
                RelationKind::ShowdownTerminal,
                showdown_terminal_circuit_id(),
                "apply_showdown_terminal_v1",
            ),
            field_digest(NativeField::from_u64(711)).unwrap(),
            11,
        )
        .unwrap();
        assert_eq!(terminal_admission.state.head, terminal.post_head);
        assert_eq!(terminal_admission.job.expected_aleo_head.overlay_status, 0);

        let next = terminal
            .post_state
            .prepare_next_hand(
                NativeField::from_u64(812),
                std::array::from_fn(|index| (51 - index) as u8),
                manifest,
            )
            .unwrap();
        let next_admission = build_next_hand_admission(
            &next,
            &deployment(
                RelationKind::NextHand,
                next_hand_circuit_id(),
                "apply_next_hand_v1",
            ),
            field_digest(NativeField::from_u64(712)).unwrap(),
            12,
        )
        .unwrap();
        assert_eq!(next_admission.state.head, next.post_head);
        assert_eq!(next_admission.job.expected_aleo_head.overlay_status, 1);
        assert_eq!(next_admission.job.expected_aleo_head.overlay_action, 0);
    }

    #[test]
    fn browser_protocol_attachment_is_bound_to_context_and_seat_key() {
        let context = AleoProtocolContext {
            circuit_id: AleoField(NativeField::from_u64(901)),
            table_id: AleoField(NativeField::from_u64(902)),
            hand_id: 7,
            action_index: 3,
            command_digest: AleoField(NativeField::from_u64(903)),
        };
        let player = AleoProtocolPlayer::from_seed(b"wallet-derived-test-seed");
        let bundle =
            AleoProtocolProofBundle::Schnorr(player.ownership_proof(context, &mut OsRng).unwrap());
        let bytes = borsh::to_vec(&bundle).unwrap();
        let decoded = verify_protocol_attachment(&bytes, context, player.public_key()).unwrap();
        assert_eq!(decoded, bundle);

        let mut wrong_context = context;
        wrong_context.action_index += 1;
        assert!(verify_protocol_attachment(&bytes, wrong_context, player.public_key()).is_err());
        let other = AleoProtocolPlayer::from_seed(b"another-wallet");
        assert!(verify_protocol_attachment(&bytes, context, other.public_key()).is_err());

        let mut corrupted = bytes;
        let last = corrupted.len() - 1;
        corrupted[last] ^= 1;
        assert!(verify_protocol_attachment(&corrupted, context, player.public_key()).is_err());
    }
}
