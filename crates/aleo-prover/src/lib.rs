//! Fixed-key Aleo-native Varuna proving worker.
//!
//! It owns authenticated PK loading, relation-specific assignment construction,
//! deployment-only fixed-key setup, and exact proof serialization. It consumes
//! `aleo-game` witness codecs directly and has no host poker state, zchain,
//! Stwo, HTTP, or compatibility adapter.

#[cfg(feature = "keygen-fixtures")]
mod keygen_fixtures;

pub use aleo_deployment::PRODUCT_RELATIONS as SUPPORTED_PROVER_RELATIONS;
#[cfg(feature = "keygen-fixtures")]
pub use keygen_fixtures::canonical_keygen_payloads;

use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

use aleo_coordinator::{
    ALEO_VARUNA_PROOF_BYTES, ProvedArtifact, ProvingFailure, ProvingPayload, RelationKind,
    RelationProver, WorkerBinding,
};
use aleo_deployment::AuthenticatedDeploymentRegistry;
use aleo_game::{
    ContinueWitness, PreparedCallRoundAdvance, PreparedCheckRoundAdvance, PreparedContinue,
    PreparedFoldUncontestedTerminal, PreparedNextHand, PreparedRevealComplete,
    PreparedShowdownReady, PreparedShowdownTerminal,
};
use aleo_varuna::{
    NativeField, derive_bet_continue_public_inputs, derive_call_continue_public_inputs,
    derive_call_round_advance_overlay_public_inputs, derive_call_round_advance_public_inputs,
    derive_check_continue_public_inputs, derive_check_round_advance_public_inputs,
    derive_fold_continue_public_inputs, derive_fold_uncontested_terminal_public_inputs,
    derive_next_hand_public_inputs, derive_raise_continue_public_inputs,
    derive_reveal_complete_public_inputs, derive_round_advance_overlay_public_inputs,
    derive_showdown_ready_public_inputs, derive_showdown_ready_rit_public_inputs,
    derive_showdown_terminal_public_inputs, derive_showdown_terminal_rit_public_inputs,
    evaluate_bet_continue_assignment, evaluate_call_continue_assignment,
    evaluate_call_round_advance_assignment, evaluate_call_round_advance_overlay_assignment,
    evaluate_check_continue_assignment, evaluate_check_round_advance_assignment,
    evaluate_fold_continue_assignment, evaluate_fold_uncontested_terminal_assignment,
    evaluate_next_hand_assignment, evaluate_raise_continue_assignment,
    evaluate_reveal_complete_assignment, evaluate_round_advance_overlay_assignment,
    evaluate_showdown_ready_assignment, evaluate_showdown_ready_rit_assignment,
    evaluate_showdown_terminal_assignment, evaluate_showdown_terminal_rit_assignment,
};
use snarkvm_algorithms::snark::varuna::VarunaVersion;
use snarkvm_circuit::{Aleo, Assignment, prelude::AleoV0};
use snarkvm_console::{
    network::MainnetV0,
    prelude::{FromBytes, ToBytes},
};
use snarkvm_synthesizer_snark::{ProvingKey, UniversalSRS};
use thiserror::Error;

pub const CHECK_CONTINUE_LABEL: &str = "zgame_aleo_check_continue_v1";
pub const CALL_CONTINUE_LABEL: &str = "zgame_aleo_call_continue_v1";
pub const RAISE_CONTINUE_LABEL: &str = "zgame_aleo_raise_continue_v1";
pub const BET_CONTINUE_LABEL: &str = "zgame_aleo_bet_continue_v1";
pub const FOLD_CONTINUE_LABEL: &str = "zgame_aleo_fold_continue_v1";
pub const CHECK_ROUND_ADVANCE_LABEL: &str = "zgame_aleo_check_round_advance_v2";
pub const ROUND_ADVANCE_OVERLAY_LABEL: &str = "zgame_aleo_round_advance_overlay_v2";
pub const CALL_ROUND_ADVANCE_LABEL: &str = "zgame_aleo_call_round_advance_v2";
pub const CALL_ROUND_ADVANCE_OVERLAY_LABEL: &str = "zgame_aleo_call_round_advance_overlay_v2";
pub const REVEAL_COMPLETE_LABEL: &str = "zgame_aleo_reveal_complete_v1";
pub const SHOWDOWN_READY_LABEL: &str = "zgame_aleo_showdown_ready_v3";
pub const SHOWDOWN_READY_RIT_LABEL: &str = "zgame_aleo_showdown_ready_rit_v3";
pub const SHOWDOWN_TERMINAL_LABEL: &str = "zgame_aleo_showdown_terminal_v1";
pub const SHOWDOWN_TERMINAL_RIT_LABEL: &str = "zgame_aleo_showdown_terminal_rit_v1";
pub const NEXT_HAND_LABEL: &str = "zgame_aleo_next_hand_v3";
pub const FOLD_UNCONTESTED_TERMINAL_LABEL: &str = "zgame_aleo_fold_uncontested_terminal_v1";

#[derive(Debug, Error)]
pub enum ProverError {
    #[error("unsupported Aleo-native proving relation {0:?}")]
    Unsupported(RelationKind),
    #[error("authenticated deployment: {0}")]
    Deployment(String),
    #[error("invalid proving payload: {0}")]
    Invalid(String),
    #[error("decode proving key: {0}")]
    Key(String),
}

pub type Result<T> = std::result::Result<T, ProverError>;

type NativeAssignment = Assignment<<AleoV0 as snarkvm_circuit::Environment>::BaseField>;

struct BuiltAssignment {
    label: &'static str,
    satisfied: bool,
    assignment: NativeAssignment,
}

struct BuiltAssignments {
    parent: BuiltAssignment,
    overlay: Option<BuiltAssignment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedKeyReport {
    pub relation: RelationKind,
    pub parent_proving_key: PathBuf,
    pub parent_verifying_key: PathBuf,
    pub overlay_proving_key: Option<PathBuf>,
    pub overlay_verifying_key: Option<PathBuf>,
}

pub struct NativeRelationProver {
    binding: WorkerBinding,
    parent_key: ProvingKey<MainnetV0>,
    overlay_key: Option<ProvingKey<MainnetV0>>,
}

impl NativeRelationProver {
    pub fn load(
        registry: &AuthenticatedDeploymentRegistry,
        relation: RelationKind,
    ) -> Result<Self> {
        relation_label(relation)?;
        let deployment = aleo_coordinator::DeploymentRegistry::relation(registry, relation)
            .map_err(ProverError::Deployment)?;
        let parent = registry
            .load_proving_key(relation)
            .map_err(|error| ProverError::Deployment(error.to_string()))?;
        let overlay = registry
            .load_overlay_proving_key(relation)
            .map_err(|error| ProverError::Deployment(error.to_string()))?;
        let parent_key = decode_key(&parent.bytes)?;
        let overlay_key = overlay
            .as_ref()
            .map(|artifact| decode_key(&artifact.bytes))
            .transpose()?;
        if overlay_key.is_some() != deployment.overlay.is_some() {
            return Err(ProverError::Invalid(
                "authenticated deployment and loaded overlay key shape disagree".into(),
            ));
        }
        Ok(Self {
            binding: deployment.worker_binding(),
            parent_key,
            overlay_key,
        })
    }

    pub const fn binding(&self) -> WorkerBinding {
        self.binding
    }
}

impl RelationProver for NativeRelationProver {
    fn binding(&self) -> WorkerBinding {
        self.binding
    }

    fn prove(
        &mut self,
        payload: &ProvingPayload,
    ) -> std::result::Result<ProvedArtifact, ProvingFailure> {
        if payload.relation != self.binding.relation {
            return Err(permanent(
                "payload relation differs from the worker binding",
            ));
        }
        if payload.parent.circuit_id != self.binding.parent_circuit_id
            || payload.parent.manifest_digest != self.binding.parent_manifest_digest
            || payload
                .overlay
                .as_ref()
                .map(|binding| (binding.circuit_id, binding.manifest_digest))
                != self.binding.overlay
        {
            return Err(permanent(
                "payload relation keys differ from the authenticated worker binding",
            ));
        }
        let result = build_assignments(payload).and_then(|built| {
            let parent_proof = prove_built_assignment(&self.parent_key, built.parent)?;
            let overlay_proof = match built.overlay {
                Some(overlay) => {
                    let key = self.overlay_key.as_ref().ok_or_else(|| {
                        ProverError::Invalid(
                            "relation worker is missing its overlay proving key".into(),
                        )
                    })?;
                    Some(prove_built_assignment(key, overlay)?)
                }
                None => {
                    if self.overlay_key.is_some() {
                        return Err(ProverError::Invalid(
                            "relation without an overlay loaded an overlay proving key".into(),
                        ));
                    }
                    None
                }
            };
            ProvedArtifact::new(payload, parent_proof, overlay_proof)
                .map_err(|error| ProverError::Invalid(error.to_string()))
        });
        result.map_err(|error| permanent(error.to_string()))
    }
}

fn build_assignments(payload: &ProvingPayload) -> Result<BuiltAssignments> {
    match payload.relation {
        RelationKind::CheckContinue
        | RelationKind::CallContinue
        | RelationKind::RaiseContinue
        | RelationKind::BetContinue
        | RelationKind::FoldContinue => build_continue_assignment(payload),
        RelationKind::CallRoundAdvance => build_call_round_assignments(payload),
        RelationKind::CheckRoundAdvance => build_check_round_assignments(payload),
        RelationKind::RevealComplete => build_reveal_complete_assignment(payload),
        RelationKind::ShowdownReady | RelationKind::ShowdownReadyRit => {
            build_showdown_ready_assignment(payload)
        }
        RelationKind::ShowdownTerminal | RelationKind::ShowdownTerminalRit => {
            build_showdown_terminal_assignment(payload)
        }
        RelationKind::FoldUncontestedTerminal => build_fold_terminal_assignment(payload),
        RelationKind::NextHand => build_next_hand_assignment(payload),
        relation => Err(ProverError::Unsupported(relation)),
    }
}

fn single_assignment(
    label: &'static str,
    (satisfied, assignment): (bool, NativeAssignment),
) -> BuiltAssignments {
    BuiltAssignments {
        parent: BuiltAssignment {
            label,
            satisfied,
            assignment,
        },
        overlay: None,
    }
}

fn build_continue_assignment(payload: &ProvingPayload) -> Result<BuiltAssignments> {
    if payload.overlay.is_some() || payload.overlay_statement.is_some() {
        return Err(ProverError::Invalid(
            "continue payload unexpectedly contains an overlay relation".into(),
        ));
    }
    let statement = statement_fields(payload, false)?;
    let fee_config_hash = statement[12];
    let (relation, witness) = PreparedContinue::decode_witness_v1(&payload.witness)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    if relation != payload.relation {
        return Err(ProverError::Invalid(
            "continue witness relation differs from the payload".into(),
        ));
    }
    let manifest = match &witness {
        ContinueWitness::Check(value) => value.async_transition.manifest_digest,
        ContinueWitness::Call(value) => value.async_transition.manifest_digest,
        ContinueWitness::Raise(value) => value.async_transition.manifest_digest,
        ContinueWitness::Bet(value) => value.async_transition.manifest_digest,
        ContinueWitness::Fold(value) => value.async_transition.manifest_digest,
    };
    let (expected, built) = match witness {
        ContinueWitness::Check(witness) => {
            let public = derive_check_continue_public_inputs(&witness, manifest, fee_config_hash)
                .map_err(ProverError::Invalid)?;
            let expected = public.to_console_fields().to_vec();
            let built = single_assignment(
                CHECK_CONTINUE_LABEL,
                evaluate_check_continue_assignment(&public, &witness),
            );
            (expected, built)
        }
        ContinueWitness::Call(witness) => {
            let public = derive_call_continue_public_inputs(&witness, manifest, fee_config_hash)
                .map_err(ProverError::Invalid)?;
            let expected = public.to_console_fields().to_vec();
            let built = single_assignment(
                CALL_CONTINUE_LABEL,
                evaluate_call_continue_assignment(&public, &witness),
            );
            (expected, built)
        }
        ContinueWitness::Raise(witness) => {
            let public = derive_raise_continue_public_inputs(&witness, manifest, fee_config_hash)
                .map_err(ProverError::Invalid)?;
            let expected = public.to_console_fields().to_vec();
            let built = single_assignment(
                RAISE_CONTINUE_LABEL,
                evaluate_raise_continue_assignment(&public, &witness),
            );
            (expected, built)
        }
        ContinueWitness::Bet(witness) => {
            let public = derive_bet_continue_public_inputs(&witness, manifest, fee_config_hash)
                .map_err(ProverError::Invalid)?;
            let expected = public.to_console_fields().to_vec();
            let built = single_assignment(
                BET_CONTINUE_LABEL,
                evaluate_bet_continue_assignment(&public, &witness),
            );
            (expected, built)
        }
        ContinueWitness::Fold(witness) => {
            let public = derive_fold_continue_public_inputs(&witness, manifest, fee_config_hash)
                .map_err(ProverError::Invalid)?;
            let expected = public.to_console_fields().to_vec();
            let built = single_assignment(
                FOLD_CONTINUE_LABEL,
                evaluate_fold_continue_assignment(&public, &witness),
            );
            (expected, built)
        }
    };
    if expected != statement {
        return Err(ProverError::Invalid(
            "continue statement differs from the decoded native witness".into(),
        ));
    }
    Ok(built)
}

fn build_call_round_assignments(payload: &ProvingPayload) -> Result<BuiltAssignments> {
    let parent_statement = statement_fields(payload, false)?;
    let overlay_statement = statement_fields(payload, true)?;
    let fee_config_hash = parent_statement[12];
    let witness = PreparedCallRoundAdvance::decode_witness_v1(&payload.witness)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    let manifest = witness.async_transition.manifest_digest;
    let parent = derive_call_round_advance_public_inputs(&witness, manifest, fee_config_hash)
        .map_err(ProverError::Invalid)?;
    let overlay =
        derive_call_round_advance_overlay_public_inputs(&witness).map_err(ProverError::Invalid)?;
    if parent.to_console_fields().as_slice() != parent_statement
        || overlay.to_console_fields().as_slice() != overlay_statement
    {
        return Err(ProverError::Invalid(
            "call round statement differs from the decoded native witness".into(),
        ));
    }
    let (parent_satisfied, parent_assignment) =
        evaluate_call_round_advance_assignment(&parent, &witness);
    let (overlay_satisfied, overlay_assignment) =
        evaluate_call_round_advance_overlay_assignment(&overlay, &witness);
    Ok(BuiltAssignments {
        parent: BuiltAssignment {
            label: CALL_ROUND_ADVANCE_LABEL,
            satisfied: parent_satisfied,
            assignment: parent_assignment,
        },
        overlay: Some(BuiltAssignment {
            label: CALL_ROUND_ADVANCE_OVERLAY_LABEL,
            satisfied: overlay_satisfied,
            assignment: overlay_assignment,
        }),
    })
}

fn build_check_round_assignments(payload: &ProvingPayload) -> Result<BuiltAssignments> {
    let parent_statement = statement_fields(payload, false)?;
    let overlay_statement = statement_fields(payload, true)?;
    let fee_config_hash = parent_statement[12];
    let witness = PreparedCheckRoundAdvance::decode_witness_v1(&payload.witness)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    let manifest = witness.async_transition.manifest_digest;
    let parent = derive_check_round_advance_public_inputs(&witness, manifest, fee_config_hash)
        .map_err(ProverError::Invalid)?;
    let overlay =
        derive_round_advance_overlay_public_inputs(&witness).map_err(ProverError::Invalid)?;
    if parent.to_console_fields().as_slice() != parent_statement
        || overlay.to_console_fields().as_slice() != overlay_statement
    {
        return Err(ProverError::Invalid(
            "check round statement differs from the decoded native witness".into(),
        ));
    }
    let (parent_satisfied, parent_assignment) =
        evaluate_check_round_advance_assignment(&parent, &witness);
    let (overlay_satisfied, overlay_assignment) =
        evaluate_round_advance_overlay_assignment(&overlay, &witness);
    Ok(BuiltAssignments {
        parent: BuiltAssignment {
            label: CHECK_ROUND_ADVANCE_LABEL,
            satisfied: parent_satisfied,
            assignment: parent_assignment,
        },
        overlay: Some(BuiltAssignment {
            label: ROUND_ADVANCE_OVERLAY_LABEL,
            satisfied: overlay_satisfied,
            assignment: overlay_assignment,
        }),
    })
}

fn build_reveal_complete_assignment(payload: &ProvingPayload) -> Result<BuiltAssignments> {
    if payload.overlay.is_some() || payload.overlay_statement.is_some() {
        return Err(ProverError::Invalid(
            "reveal-complete payload unexpectedly contains an overlay relation".into(),
        ));
    }
    let statement = statement_fields(payload, false)?;
    let fee_config_hash = statement[12];
    let witness = PreparedRevealComplete::decode_witness_v1(&payload.witness)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    let manifest = witness.async_transition.manifest_digest;
    let public = derive_reveal_complete_public_inputs(&witness, manifest, fee_config_hash)
        .map_err(ProverError::Invalid)?;
    if public.to_console_fields().as_slice() != statement {
        return Err(ProverError::Invalid(
            "reveal-complete statement differs from the decoded native witness".into(),
        ));
    }
    Ok(single_assignment(
        REVEAL_COMPLETE_LABEL,
        evaluate_reveal_complete_assignment(&public, &witness),
    ))
}

fn build_showdown_ready_assignment(payload: &ProvingPayload) -> Result<BuiltAssignments> {
    if payload.overlay.is_some() || payload.overlay_statement.is_some() {
        return Err(ProverError::Invalid(
            "showdown READY payload unexpectedly contains an overlay relation".into(),
        ));
    }
    let statement = statement_fields(payload, false)?;
    let fee_config_hash = statement[12];
    let (relation, witness) = PreparedShowdownReady::decode_witness_v1(&payload.witness)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    if relation != payload.relation {
        return Err(ProverError::Invalid(
            "showdown READY witness relation differs from the payload".into(),
        ));
    }
    let manifest = witness.async_transition.manifest_digest;
    let (expected, built) = match relation {
        RelationKind::ShowdownReady => {
            let public = derive_showdown_ready_public_inputs(&witness, manifest, fee_config_hash)
                .map_err(ProverError::Invalid)?;
            let built = single_assignment(
                SHOWDOWN_READY_LABEL,
                evaluate_showdown_ready_assignment(&public, &witness),
            );
            (public.to_console_fields().to_vec(), built)
        }
        RelationKind::ShowdownReadyRit => {
            let public =
                derive_showdown_ready_rit_public_inputs(&witness, manifest, fee_config_hash)
                    .map_err(ProverError::Invalid)?;
            let built = single_assignment(
                SHOWDOWN_READY_RIT_LABEL,
                evaluate_showdown_ready_rit_assignment(&public, &witness),
            );
            (public.to_console_fields().to_vec(), built)
        }
        _ => {
            return Err(ProverError::Invalid(
                "decoded witness is not a showdown READY relation".into(),
            ));
        }
    };
    if expected != statement {
        return Err(ProverError::Invalid(
            "showdown READY statement differs from the decoded native witness".into(),
        ));
    }
    Ok(built)
}

fn build_showdown_terminal_assignment(payload: &ProvingPayload) -> Result<BuiltAssignments> {
    if payload.overlay.is_some() || payload.overlay_statement.is_some() {
        return Err(ProverError::Invalid(
            "showdown terminal payload unexpectedly contains an overlay relation".into(),
        ));
    }
    let statement = statement_fields(payload, false)?;
    let (relation, witness) = PreparedShowdownTerminal::decode_witness_v1(&payload.witness)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    if relation != payload.relation {
        return Err(ProverError::Invalid(
            "showdown terminal witness relation differs from the payload".into(),
        ));
    }
    let manifest = witness.async_transition.manifest_digest;
    let (expected, built) = match relation {
        RelationKind::ShowdownTerminal => {
            let public = derive_showdown_terminal_public_inputs(&witness, manifest)
                .map_err(ProverError::Invalid)?;
            let built = single_assignment(
                SHOWDOWN_TERMINAL_LABEL,
                evaluate_showdown_terminal_assignment(&public, &witness),
            );
            (public.to_console_fields().to_vec(), built)
        }
        RelationKind::ShowdownTerminalRit => {
            let public = derive_showdown_terminal_rit_public_inputs(&witness, manifest)
                .map_err(ProverError::Invalid)?;
            let built = single_assignment(
                SHOWDOWN_TERMINAL_RIT_LABEL,
                evaluate_showdown_terminal_rit_assignment(&public, &witness),
            );
            (public.to_console_fields().to_vec(), built)
        }
        _ => {
            return Err(ProverError::Invalid(
                "decoded witness is not a showdown terminal relation".into(),
            ));
        }
    };
    if expected != statement {
        return Err(ProverError::Invalid(
            "showdown terminal statement differs from the decoded native witness".into(),
        ));
    }
    Ok(built)
}

fn build_fold_terminal_assignment(payload: &ProvingPayload) -> Result<BuiltAssignments> {
    if payload.overlay.is_some() || payload.overlay_statement.is_some() {
        return Err(ProverError::Invalid(
            "fold terminal payload unexpectedly contains an overlay relation".into(),
        ));
    }
    let statement = statement_fields(payload, false)?;
    let witness = PreparedFoldUncontestedTerminal::decode_witness_v1(&payload.witness)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    let manifest = witness.async_transition.manifest_digest;
    let public = derive_fold_uncontested_terminal_public_inputs(&witness, manifest)
        .map_err(ProverError::Invalid)?;
    if public.to_console_fields().as_slice() != statement {
        return Err(ProverError::Invalid(
            "fold terminal statement differs from the decoded native witness".into(),
        ));
    }
    Ok(single_assignment(
        FOLD_UNCONTESTED_TERMINAL_LABEL,
        evaluate_fold_uncontested_terminal_assignment(&public, &witness),
    ))
}

fn build_next_hand_assignment(payload: &ProvingPayload) -> Result<BuiltAssignments> {
    if payload.overlay.is_some() || payload.overlay_statement.is_some() {
        return Err(ProverError::Invalid(
            "next-hand payload unexpectedly contains an overlay relation".into(),
        ));
    }
    let statement = statement_fields(payload, false)?;
    let fee_config_hash = statement[13];
    let witness = PreparedNextHand::decode_witness_v1(&payload.witness)
        .map_err(|error| ProverError::Invalid(error.to_string()))?;
    let manifest = witness.transition.manifest_digest;
    let public = derive_next_hand_public_inputs(&witness, manifest, fee_config_hash)
        .map_err(ProverError::Invalid)?;
    if public.to_console_fields().as_slice() != statement {
        return Err(ProverError::Invalid(
            "next-hand statement differs from the decoded native witness".into(),
        ));
    }
    Ok(single_assignment(
        NEXT_HAND_LABEL,
        evaluate_next_hand_assignment(&public, &witness),
    ))
}

/// Generate deployment-only fixed PK/VK artifacts from canonical native
/// proving payloads. Payload values select a valid assignment, while Varuna's
/// fixed circuit shape determines the generated keys.
///
/// The output directory must not already exist. This keeps key generation
/// separate from the online worker and prevents accidental key replacement.
pub fn generate_keys_from_payloads<'a>(
    payloads: impl IntoIterator<Item = &'a ProvingPayload>,
    output_dir: impl AsRef<Path>,
) -> Result<Vec<GeneratedKeyReport>> {
    let mut seen = BTreeSet::new();
    let mut built = Vec::new();
    for payload in payloads {
        if !seen.insert(payload.relation) {
            return Err(ProverError::Invalid(format!(
                "duplicate key-generation payload for {:?}",
                payload.relation
            )));
        }
        let assignments = build_assignments(payload)?;
        ensure_satisfied(&assignments.parent)?;
        if let Some(overlay) = &assignments.overlay {
            ensure_satisfied(overlay)?;
        }
        built.push((payload.relation, assignments));
    }
    if built.is_empty() {
        return Err(ProverError::Invalid(
            "key generation requires at least one native payload".into(),
        ));
    }
    let output_dir = output_dir.as_ref();
    fs::create_dir(output_dir).map_err(|error| {
        ProverError::Key(format!(
            "create new key directory {}: {error}",
            output_dir.display()
        ))
    })?;
    AleoV0::initialize_global_constants();
    let srs = UniversalSRS::<MainnetV0>::load()
        .map_err(|error| ProverError::Key(format!("load universal SRS: {error}")))?;
    let mut reports = Vec::with_capacity(built.len());
    for (relation, assignments) in built {
        let spec = aleo_deployment::relation_specs()
            .iter()
            .find(|spec| spec.relation == relation)
            .ok_or(ProverError::Unsupported(relation))?;
        let (parent_pk, parent_vk) = srs
            .to_circuit_key(assignments.parent.label, &assignments.parent.assignment)
            .map_err(|error| {
                ProverError::Key(format!("setup {}: {error}", assignments.parent.label))
            })?;
        let parent_proving_key = output_dir.join(format!("{}.pk", spec.artifact_stem));
        let parent_verifying_key = output_dir.join(format!("{}.vk", spec.artifact_stem));
        write_key(&parent_proving_key, &parent_pk)?;
        write_key(&parent_verifying_key, &parent_vk)?;
        let (overlay_proving_key, overlay_verifying_key) = match (spec.overlay, assignments.overlay)
        {
            (Some(overlay_spec), Some(overlay)) => {
                let (overlay_pk, overlay_vk) = srs
                    .to_circuit_key(overlay.label, &overlay.assignment)
                    .map_err(|error| {
                        ProverError::Key(format!("setup {}: {error}", overlay.label))
                    })?;
                let pk = output_dir.join(format!("{}.pk", overlay_spec.artifact_stem));
                let vk = output_dir.join(format!("{}.vk", overlay_spec.artifact_stem));
                write_key(&pk, &overlay_pk)?;
                write_key(&vk, &overlay_vk)?;
                (Some(pk), Some(vk))
            }
            (None, None) => (None, None),
            _ => {
                return Err(ProverError::Invalid(format!(
                    "key-generation overlay shape differs for {relation:?}"
                )));
            }
        };
        reports.push(GeneratedKeyReport {
            relation,
            parent_proving_key,
            parent_verifying_key,
            overlay_proving_key,
            overlay_verifying_key,
        });
    }
    Ok(reports)
}

fn ensure_satisfied(built: &BuiltAssignment) -> Result<()> {
    if built.satisfied {
        Ok(())
    } else {
        Err(ProverError::Invalid(format!(
            "{} key-generation assignment is unsatisfied",
            built.label
        )))
    }
}

fn write_key<T: ToBytes>(path: &Path, key: &T) -> Result<()> {
    let mut bytes = Vec::new();
    key.write_le(&mut bytes)
        .map_err(|error| ProverError::Key(format!("encode key {}: {error}", path.display())))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| ProverError::Key(format!("create key {}: {error}", path.display())))?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| ProverError::Key(format!("persist key {}: {error}", path.display())))
}

pub fn relation_label(relation: RelationKind) -> Result<&'static str> {
    match relation {
        RelationKind::CheckContinue => Ok(CHECK_CONTINUE_LABEL),
        RelationKind::CallContinue => Ok(CALL_CONTINUE_LABEL),
        RelationKind::RaiseContinue => Ok(RAISE_CONTINUE_LABEL),
        RelationKind::BetContinue => Ok(BET_CONTINUE_LABEL),
        RelationKind::FoldContinue => Ok(FOLD_CONTINUE_LABEL),
        RelationKind::CallRoundAdvance => Ok(CALL_ROUND_ADVANCE_LABEL),
        RelationKind::CheckRoundAdvance => Ok(CHECK_ROUND_ADVANCE_LABEL),
        RelationKind::RevealComplete => Ok(REVEAL_COMPLETE_LABEL),
        RelationKind::ShowdownReady => Ok(SHOWDOWN_READY_LABEL),
        RelationKind::ShowdownReadyRit => Ok(SHOWDOWN_READY_RIT_LABEL),
        RelationKind::ShowdownTerminal => Ok(SHOWDOWN_TERMINAL_LABEL),
        RelationKind::ShowdownTerminalRit => Ok(SHOWDOWN_TERMINAL_RIT_LABEL),
        RelationKind::FoldUncontestedTerminal => Ok(FOLD_UNCONTESTED_TERMINAL_LABEL),
        RelationKind::NextHand => Ok(NEXT_HAND_LABEL),
        relation => Err(ProverError::Unsupported(relation)),
    }
}

fn decode_key(bytes: &[u8]) -> Result<ProvingKey<MainnetV0>> {
    let mut cursor = Cursor::new(bytes);
    let key = ProvingKey::<MainnetV0>::read_le(&mut cursor)
        .map_err(|error| ProverError::Key(error.to_string()))?;
    if cursor.position() != bytes.len() as u64 {
        return Err(ProverError::Key(
            "proving key artifact contains trailing bytes".into(),
        ));
    }
    Ok(key)
}

fn statement_fields(payload: &ProvingPayload, overlay: bool) -> Result<Vec<NativeField>> {
    let statement = if overlay {
        payload
            .overlay_statement
            .as_ref()
            .ok_or_else(|| ProverError::Invalid("overlay statement is missing".into()))?
    } else {
        &payload.parent_statement
    };
    let expected = if overlay {
        payload
            .relation
            .overlay_public_input_count()
            .ok_or_else(|| ProverError::Invalid("relation has no overlay statement".into()))?
    } else {
        payload.relation.parent_public_input_count()
    } as usize;
    if statement.fields.len() != expected + 1 || statement.fields[0] != one_field_digest() {
        return Err(ProverError::Invalid(
            "Leo statement leading field or length is not canonical".into(),
        ));
    }
    statement.fields[1..]
        .iter()
        .map(|digest| {
            let mut cursor = Cursor::new(digest.as_slice());
            NativeField::read_le(&mut cursor)
                .map_err(|error| ProverError::Invalid(format!("decode statement field: {error}")))
        })
        .collect()
}

fn one_field_digest() -> [u8; 32] {
    let mut one = [0u8; 32];
    one[0] = 1;
    one
}

fn prove_assignment(
    key: &ProvingKey<MainnetV0>,
    label: &str,
    (satisfied, assignment): (
        bool,
        snarkvm_circuit::Assignment<
            <snarkvm_circuit::AleoV0 as snarkvm_circuit::Environment>::BaseField,
        >,
    ),
) -> Result<Vec<u8>> {
    if !satisfied {
        return Err(ProverError::Invalid(format!(
            "{label} assignment is unsatisfied"
        )));
    }
    let proof = key
        .prove(label, VarunaVersion::V2, &assignment, &mut rand_10::rng())
        .map_err(|error| ProverError::Key(format!("prove {label}: {error}")))?;
    let mut bytes = Vec::with_capacity(ALEO_VARUNA_PROOF_BYTES);
    proof
        .write_le(&mut bytes)
        .map_err(|error| ProverError::Key(format!("encode {label} proof: {error}")))?;
    if bytes.len() != ALEO_VARUNA_PROOF_BYTES {
        return Err(ProverError::Key(format!(
            "{label} proof length {} differs from {ALEO_VARUNA_PROOF_BYTES}",
            bytes.len()
        )));
    }
    Ok(bytes)
}

fn prove_built_assignment(key: &ProvingKey<MainnetV0>, built: BuiltAssignment) -> Result<Vec<u8>> {
    prove_assignment(key, built.label, (built.satisfied, built.assignment))
}

fn permanent(message: impl Into<String>) -> ProvingFailure {
    ProvingFailure::Permanent(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_migrated_native_product_relations_have_worker_labels() {
        for relation in [
            RelationKind::CheckContinue,
            RelationKind::CallContinue,
            RelationKind::RaiseContinue,
            RelationKind::BetContinue,
            RelationKind::FoldContinue,
            RelationKind::CheckRoundAdvance,
            RelationKind::CallRoundAdvance,
            RelationKind::RevealComplete,
            RelationKind::ShowdownReady,
            RelationKind::ShowdownReadyRit,
            RelationKind::ShowdownTerminal,
            RelationKind::ShowdownTerminalRit,
            RelationKind::FoldUncontestedTerminal,
            RelationKind::NextHand,
        ] {
            assert!(relation_label(relation).unwrap().starts_with("zgame_aleo_"));
        }
        assert!(relation_label(RelationKind::BettingTimeoutContinue).is_err());
        assert!(relation_label(RelationKind::BettingTimeoutTerminal).is_err());
    }

    #[cfg(feature = "keygen-fixtures")]
    #[test]
    fn canonical_keygen_payloads_cover_the_exact_product_worker_set() {
        let payloads = canonical_keygen_payloads().unwrap();
        assert_eq!(payloads.len(), SUPPORTED_PROVER_RELATIONS.len());
        for relation in SUPPORTED_PROVER_RELATIONS {
            let payload = payloads
                .iter()
                .find(|payload| payload.relation == *relation)
                .unwrap();
            assert_eq!(
                ProvingPayload::decode(&payload.encode().unwrap()).unwrap(),
                *payload
            );
        }
    }

    #[cfg(feature = "prover-tests")]
    #[test]
    fn canonical_keygen_assignments_are_all_satisfied() {
        for payload in canonical_keygen_payloads().unwrap() {
            let built = build_assignments(&payload).unwrap();
            assert!(built.parent.satisfied, "{:?} parent", payload.relation);
            if let Some(overlay) = built.overlay {
                assert!(overlay.satisfied, "{:?} overlay", payload.relation);
            }
        }
    }

    #[cfg(feature = "prover-tests")]
    #[test]
    fn canonical_round_keygen_assignments_are_satisfied() {
        for payload in canonical_keygen_payloads()
            .unwrap()
            .into_iter()
            .filter(|payload| {
                matches!(
                    payload.relation,
                    RelationKind::CheckRoundAdvance | RelationKind::CallRoundAdvance
                )
            })
        {
            let built = build_assignments(&payload).unwrap();
            assert!(built.parent.satisfied, "{:?} parent", payload.relation);
            assert!(
                built.overlay.as_ref().unwrap().satisfied,
                "{:?} overlay",
                payload.relation
            );
        }
    }

    #[cfg(feature = "prover-tests")]
    #[test]
    fn fixed_key_worker_proves_and_verifies_a_decoded_check_payload() {
        use aleo_coordinator::{
            ActorAuthorization, LeoPublicStatement, RelationBinding, RelationProver,
        };
        use aleo_game::{BettingAction, BettingTableState, ContinuePublic};
        use aleo_varuna::{
            BettingGlobal, BettingLifecycle, BettingRules, FeeConfig, MAX_SEATS, RoundOverlayState,
            SeatOpening, check_continue_circuit_id, incremental_state::hash_rules_native,
        };
        use snarkvm_circuit::{Aleo, prelude::AleoV0};
        use snarkvm_synthesizer_snark::{Proof, UniversalSRS};

        fn digest(field: NativeField) -> [u8; 32] {
            field.to_bytes_le().unwrap().try_into().unwrap()
        }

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

        let table = NativeField::from_u64(100);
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
        let state = BettingTableState {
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
                opening_root: NativeField::from_u64(106),
                economic_state_root: NativeField::from_u64(107),
                table_id: table,
                hand_id: 7,
                action_index: 1,
                phase: 1,
                participant_mask: 0b111,
                shuffle_mask: 0b111,
                deck_lineage_root: NativeField::from_u64(108),
                reveal_schedule_root: NativeField::from_u64(109),
            },
            transition_commitment: NativeField::from_u64(110),
        };
        let manifest = NativeField::from_u64(500);
        let prepared = state
            .prepare_continue(BettingAction::Check, manifest)
            .unwrap();
        let mut statement_fields = vec![one_field_digest()];
        statement_fields.extend(prepared.public.fields().into_iter().map(digest));
        let parent = RelationBinding {
            circuit_id: digest(check_continue_circuit_id()),
            manifest_digest: digest(manifest),
            public_input_count: 21,
        };
        let payload = ProvingPayload::new(
            RelationKind::CheckContinue,
            parent.clone(),
            None,
            LeoPublicStatement {
                fields: statement_fields,
            },
            None,
            Some(ActorAuthorization {
                address: "aleo1testactor".into(),
                address_field: digest(NativeField::from_u64(200)),
                signature: "sign1testactorsignature".into(),
            }),
            prepared.pre_head,
            prepared.post_head,
            1,
            prepared.encode_witness_v1().unwrap(),
        )
        .unwrap();

        let ContinueWitness::Check(witness) = &prepared.witness else {
            unreachable!()
        };
        let ContinuePublic::Check(public) = &prepared.public else {
            unreachable!()
        };
        let (satisfied, assignment) = evaluate_check_continue_assignment(public, witness);
        assert!(satisfied);
        AleoV0::initialize_global_constants();
        let srs = UniversalSRS::<MainnetV0>::load().unwrap();
        let (proving_key, verifying_key) = srs
            .to_circuit_key(CHECK_CONTINUE_LABEL, &assignment)
            .unwrap();
        let binding = WorkerBinding {
            relation: RelationKind::CheckContinue,
            parent_circuit_id: parent.circuit_id,
            parent_manifest_digest: parent.manifest_digest,
            overlay: None,
        };
        let mut worker = NativeRelationProver {
            binding,
            parent_key: proving_key,
            overlay_key: None,
        };
        let artifact = RelationProver::prove(&mut worker, &payload).unwrap();
        assert_eq!(artifact.parent_proof.len(), ALEO_VARUNA_PROOF_BYTES);
        let proof = Proof::<MainnetV0>::read_le(&mut artifact.parent_proof.as_slice()).unwrap();
        let mut public_fields = vec![*NativeField::from_u64(1)];
        public_fields.extend(prepared.public.fields().iter().map(|field| **field));
        assert!(verifying_key.verify(
            CHECK_CONTINUE_LABEL,
            VarunaVersion::V2,
            &public_fields,
            &proof,
        ));
    }
}
