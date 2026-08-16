//! Authenticated deployment boundary for Aleo-native Varuna relations.
//!
//! This crate never generates an SRS or a proving key. It binds the checked-in
//! Rust relation metadata, the deployed Leo ABI and pre-generated PK/VK bytes
//! into one manifest digest that is carried by every incremental proof and
//! stored in Aleo `table_head`.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{BufReader, Read},
    path::{Component, Path, PathBuf},
    str::FromStr,
    sync::OnceLock,
};

use aleo_coordinator::{
    AleoExecutionArgumentKind, AuthenticatedRelationDeployment, AuthorityPolicy,
    DeploymentRegistry, EffectKind, FinalityPolicy, RelationBinding, RelationKind,
};
use aleo_finality::Digest;
use aleo_varuna::{
    BET_CONTINUE_PUBLIC_INPUT_COUNT, BETTING_TIMEOUT_CONTINUE_PUBLIC_INPUT_COUNT,
    BETTING_TIMEOUT_TERMINAL_PUBLIC_INPUT_COUNT, CALL_CONTINUE_PUBLIC_INPUT_COUNT,
    CALL_ROUND_ADVANCE_PUBLIC_INPUT_COUNT, CHECK_CONTINUE_PUBLIC_INPUT_COUNT,
    CHECK_ROUND_ADVANCE_PUBLIC_INPUT_COUNT, FOLD_CONTINUE_PUBLIC_INPUT_COUNT,
    FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT, NEXT_HAND_PUBLIC_INPUT_COUNT, NativeField,
    RAISE_CONTINUE_PUBLIC_INPUT_COUNT, REVEAL_COMPLETE_PUBLIC_INPUT_COUNT,
    ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT, SHOWDOWN_READY_PUBLIC_INPUT_COUNT,
    SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT, bet_continue_circuit_id,
    betting_timeout_continue_circuit_id, betting_timeout_terminal_circuit_id,
    call_continue_circuit_id, call_round_advance_circuit_id, call_round_advance_overlay_circuit_id,
    check_continue_circuit_id, check_round_advance_circuit_id, fold_continue_circuit_id,
    fold_uncontested_terminal_circuit_id, next_hand_circuit_id, raise_continue_circuit_id,
    reveal_complete_circuit_id, round_advance_overlay_circuit_id, showdown_ready_circuit_id,
    showdown_ready_rit_circuit_id, showdown_terminal_circuit_id, showdown_terminal_rit_circuit_id,
};
use blake2::{Blake2b512, Digest as BlakeDigest};
use borsh::{BorshDeserialize, BorshSerialize};
use snarkvm_console::{
    network::{MainnetV0, Network},
    prelude::{FromBytes, ToBytes},
    types::Field as ConsoleField,
};
use snarkvm_synthesizer_program::Program;
use thiserror::Error;

pub const DEPLOYMENT_MANIFEST_SCHEMA_VERSION: u16 = 10;
pub const DEPLOYMENT_NETWORK: &str = "mainnet-v0";
pub const BETTING_PROGRAM: &str = "zgame_poker_betting_core_v1.aleo";
pub const BETTING_RAISE_PROGRAM: &str = "zgame_poker_betting_raise_v1.aleo";
pub const BETTING_BET_PROGRAM: &str = "zgame_poker_betting_bet_v1.aleo";
pub const BETTING_REVEAL_PROGRAM: &str = "zgame_poker_betting_reveal_v1.aleo";
pub const STATE_PROGRAM: &str = "zgame_poker_state_v1.aleo";
/// Standalone receipt program used by server gameplay. It is intentionally
/// outside the Varuna relation manifest because it does not verify a proof.
pub const SERVER_SETTLEMENT_PROGRAM: &str = "zgame_poker_settlement_v1.aleo";
pub const ROUND_CHECK_PROGRAM: &str = "zgame_poker_round_check_v1.aleo";
pub const ROUND_CALL_PROGRAM: &str = "zgame_poker_round_call_v1.aleo";
pub const ROUND_FOLD_PROGRAM: &str = "zgame_poker_round_fold_v1.aleo";
pub const SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM: &str = "zgame_stl_toc_v1.aleo";
pub const SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM: &str = "zgame_stl_tot_v1.aleo";
pub const SETTLEMENT_NEXT_HAND_PROGRAM: &str = "zgame_stl_nex_v1.aleo";
pub const SETTLEMENT_SHOWDOWN_READY_PROGRAM: &str = "zgame_stl_srd_v1.aleo";
pub const SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM: &str = "zgame_stl_srr_v1.aleo";
pub const SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM: &str = "zgame_stl_std_v1.aleo";
pub const SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM: &str = "zgame_stl_str_v1.aleo";
pub const STATE_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_poker_state_v1.aleo");
pub const SERVER_SETTLEMENT_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_poker_settlement_v1.aleo");
pub const BETTING_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_poker_betting_core_v1.aleo");
pub const BETTING_RAISE_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_poker_betting_raise_v1.aleo");
pub const BETTING_BET_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_poker_betting_bet_v1.aleo");
pub const BETTING_REVEAL_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_poker_betting_reveal_v1.aleo");
pub const ROUND_CHECK_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_poker_round_check_v1.aleo");
pub const ROUND_CALL_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_poker_round_call_v1.aleo");
pub const ROUND_FOLD_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_poker_round_fold_v1.aleo");
pub const SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_stl_toc_v1.aleo");
pub const SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_stl_tot_v1.aleo");
pub const SETTLEMENT_NEXT_HAND_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_stl_nex_v1.aleo");
pub const SETTLEMENT_SHOWDOWN_READY_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_stl_srd_v1.aleo");
pub const SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_stl_srr_v1.aleo");
pub const SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_stl_std_v1.aleo");
pub const SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM_SOURCE: &str =
    include_str!("../../aleo-varuna/leo/zgame_stl_str_v1.aleo");
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
// The fixed ShowdownTerminal proving keys are currently about 0.86-0.97 GB.
// Keep a hard allocation bound while allowing every canonical production
// relation to authenticate and load.
pub const MAX_PROVING_KEY_BYTES: usize = 1024 * 1024 * 1024;
pub const MAX_VERIFYING_KEY_BYTES: usize = 4 * 1024 * 1024;

const ARTIFACT_DIGEST_DOMAIN: &[u8] = b"zgame.aleo.deployment.artifact.v6";
const PROGRAM_DIGEST_DOMAIN: &[u8] = b"zgame.aleo.deployment.program.v1";
const MANIFEST_DIGEST_DOMAIN: &str = "zgame.aleo.deployment.relation-manifest.v6";

/// Relations enabled by the current product worker and normal game flow.
/// Timeout relations are intentionally excluded until their admission path can
/// authenticate a finalized chain height as well as the exact confirmed head.
pub const PRODUCT_RELATIONS: &[RelationKind] = &[
    RelationKind::CheckContinue,
    RelationKind::CallContinue,
    RelationKind::RaiseContinue,
    RelationKind::BetContinue,
    RelationKind::FoldContinue,
    RelationKind::CheckRoundAdvance,
    RelationKind::CallRoundAdvance,
    RelationKind::RevealComplete,
    RelationKind::FoldUncontestedTerminal,
    RelationKind::ShowdownReady,
    RelationKind::ShowdownReadyRit,
    RelationKind::ShowdownTerminal,
    RelationKind::ShowdownTerminalRit,
    RelationKind::NextHand,
];

#[derive(Debug, Error)]
pub enum DeploymentError {
    #[error("deployment I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("deployment encoding: {0}")]
    Encoding(String),
    #[error("invalid deployment manifest: {0}")]
    Invalid(String),
    #[error("deployment artifact digest mismatch for {path}")]
    DigestMismatch { path: PathBuf },
    #[error("unknown deployed relation {0:?}")]
    UnknownRelation(RelationKind),
}

pub type Result<T> = std::result::Result<T, DeploymentError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalProgramArtifact {
    pub program_id: String,
    pub source: String,
    pub digest: Digest,
}

static CANONICAL_PROGRAM_ARTIFACTS: OnceLock<
    std::result::Result<[CanonicalProgramArtifact; 15], String>,
> = OnceLock::new();

/// Parses and canonicalizes the seven AVM programs that define the product
/// deployment. Each verifier program must import exactly the state kernel
/// owned by this repository.
pub fn canonical_program_artifacts() -> Result<[CanonicalProgramArtifact; 15]> {
    CANONICAL_PROGRAM_ARTIFACTS
        .get_or_init(|| build_canonical_program_artifacts().map_err(|error| error.to_string()))
        .clone()
        .map_err(DeploymentError::Invalid)
}

fn build_canonical_program_artifacts() -> Result<[CanonicalProgramArtifact; 15]> {
    let state = canonical_program_artifact(STATE_PROGRAM, STATE_PROGRAM_SOURCE)?;
    let betting = canonical_program_artifact(BETTING_PROGRAM, BETTING_PROGRAM_SOURCE)?;
    let betting_raise =
        canonical_program_artifact(BETTING_RAISE_PROGRAM, BETTING_RAISE_PROGRAM_SOURCE)?;
    let betting_bet = canonical_program_artifact(BETTING_BET_PROGRAM, BETTING_BET_PROGRAM_SOURCE)?;
    let betting_reveal =
        canonical_program_artifact(BETTING_REVEAL_PROGRAM, BETTING_REVEAL_PROGRAM_SOURCE)?;
    let round_check = canonical_program_artifact(ROUND_CHECK_PROGRAM, ROUND_CHECK_PROGRAM_SOURCE)?;
    let round_call = canonical_program_artifact(ROUND_CALL_PROGRAM, ROUND_CALL_PROGRAM_SOURCE)?;
    let round_fold = canonical_program_artifact(ROUND_FOLD_PROGRAM, ROUND_FOLD_PROGRAM_SOURCE)?;
    let settlement_timeout_continue = canonical_program_artifact(
        SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM,
        SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM_SOURCE,
    )?;
    let settlement_timeout_terminal = canonical_program_artifact(
        SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM,
        SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM_SOURCE,
    )?;
    let settlement_next_hand = canonical_program_artifact(
        SETTLEMENT_NEXT_HAND_PROGRAM,
        SETTLEMENT_NEXT_HAND_PROGRAM_SOURCE,
    )?;
    let settlement_showdown_ready = canonical_program_artifact(
        SETTLEMENT_SHOWDOWN_READY_PROGRAM,
        SETTLEMENT_SHOWDOWN_READY_PROGRAM_SOURCE,
    )?;
    let settlement_showdown_ready_rit = canonical_program_artifact(
        SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM,
        SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM_SOURCE,
    )?;
    let settlement_showdown_terminal = canonical_program_artifact(
        SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM,
        SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM_SOURCE,
    )?;
    let settlement_showdown_terminal_rit = canonical_program_artifact(
        SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM,
        SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM_SOURCE,
    )?;
    for (name, source) in [
        (BETTING_PROGRAM, &betting.source),
        (BETTING_RAISE_PROGRAM, &betting_raise.source),
        (BETTING_BET_PROGRAM, &betting_bet.source),
        (BETTING_REVEAL_PROGRAM, &betting_reveal.source),
        (ROUND_CHECK_PROGRAM, &round_check.source),
        (ROUND_CALL_PROGRAM, &round_call.source),
        (ROUND_FOLD_PROGRAM, &round_fold.source),
        (
            SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM,
            &settlement_timeout_continue.source,
        ),
        (
            SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM,
            &settlement_timeout_terminal.source,
        ),
        (SETTLEMENT_NEXT_HAND_PROGRAM, &settlement_next_hand.source),
        (
            SETTLEMENT_SHOWDOWN_READY_PROGRAM,
            &settlement_showdown_ready.source,
        ),
        (
            SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM,
            &settlement_showdown_ready_rit.source,
        ),
        (
            SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM,
            &settlement_showdown_terminal.source,
        ),
        (
            SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM,
            &settlement_showdown_terminal_rit.source,
        ),
    ] {
        let program = Program::<MainnetV0>::from_str(source)
            .map_err(|error| DeploymentError::Invalid(error.to_string()))?;
        let imports = program
            .imports()
            .keys()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        if imports != [STATE_PROGRAM.to_owned()] {
            return Err(DeploymentError::Invalid(format!(
                "{name} must import exactly the canonical state program"
            )));
        }
    }
    Ok([
        state,
        betting,
        betting_raise,
        betting_bet,
        betting_reveal,
        round_check,
        round_call,
        round_fold,
        settlement_timeout_continue,
        settlement_timeout_terminal,
        settlement_next_hand,
        settlement_showdown_ready,
        settlement_showdown_ready_rit,
        settlement_showdown_terminal,
        settlement_showdown_terminal_rit,
    ])
}

fn canonical_program_artifact(
    expected_program_id: &str,
    source: &str,
) -> Result<CanonicalProgramArtifact> {
    let program = Program::<MainnetV0>::from_str(source)
        .map_err(|error| DeploymentError::Invalid(error.to_string()))?;
    if program.id().to_string() != expected_program_id {
        return Err(DeploymentError::Invalid(format!(
            "embedded program ID differs from {expected_program_id}"
        )));
    }
    let source = program.to_string();
    Ok(CanonicalProgramArtifact {
        program_id: expected_program_id.into(),
        digest: domain_digest(PROGRAM_DIGEST_DOMAIN, source.as_bytes()),
        source,
    })
}

#[derive(Debug, Clone, Copy)]
pub struct RelationSpec {
    pub relation: RelationKind,
    pub circuit_id: fn() -> NativeField,
    pub public_input_count: u16,
    pub overlay: Option<OverlaySpec>,
    pub leo_program: &'static str,
    pub leo_function: &'static str,
    pub vk_mapping: &'static str,
    pub effect_kind: EffectKind,
    pub authority_policy: AuthorityPolicy,
    pub finality_policy: FinalityPolicy,
    pub actor_statement_index: Option<u16>,
    pub leo_argument_kinds: &'static [LeoArgumentKind],
    pub artifact_stem: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct OverlaySpec {
    pub circuit_id: fn() -> NativeField,
    pub public_input_count: u16,
    pub vk_mapping: &'static str,
    pub artifact_stem: &'static str,
}

pub fn relation_specs() -> &'static [RelationSpec] {
    const ACTOR_ARGS: &[LeoArgumentKind] = &[
        LeoArgumentKind::ParentStatement,
        LeoArgumentKind::ParentProof,
        LeoArgumentKind::ActorSignature,
        LeoArgumentKind::ActorAddress,
    ];
    const PERMISSIONLESS_ARGS: &[LeoArgumentKind] = &[
        LeoArgumentKind::ParentStatement,
        LeoArgumentKind::ParentProof,
    ];
    const ROUND_ADVANCE_ARGS: &[LeoArgumentKind] = &[
        LeoArgumentKind::ParentStatement,
        LeoArgumentKind::ParentProof,
        LeoArgumentKind::OverlayStatement,
        LeoArgumentKind::OverlayProof,
        LeoArgumentKind::ActorSignature,
        LeoArgumentKind::ActorAddress,
    ];
    const SPECS: &[RelationSpec] = &[
        RelationSpec {
            relation: RelationKind::CheckContinue,
            circuit_id: check_continue_circuit_id,
            public_input_count: CHECK_CONTINUE_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: BETTING_PROGRAM,
            leo_function: "apply_check_continue_v1",
            vk_mapping: "check_continue_vk",
            effect_kind: EffectKind::Continue,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: Some(15),
            leo_argument_kinds: ACTOR_ARGS,
            artifact_stem: "check_continue_v1",
        },
        RelationSpec {
            relation: RelationKind::CallContinue,
            circuit_id: call_continue_circuit_id,
            public_input_count: CALL_CONTINUE_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: BETTING_PROGRAM,
            leo_function: "apply_call_continue_v1",
            vk_mapping: "call_continue_vk",
            effect_kind: EffectKind::Continue,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: Some(15),
            leo_argument_kinds: ACTOR_ARGS,
            artifact_stem: "call_continue_v1",
        },
        RelationSpec {
            relation: RelationKind::RaiseContinue,
            circuit_id: raise_continue_circuit_id,
            public_input_count: RAISE_CONTINUE_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: BETTING_RAISE_PROGRAM,
            leo_function: "apply_raise_continue_v1",
            vk_mapping: "raise_continue_vk",
            effect_kind: EffectKind::Continue,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: Some(15),
            leo_argument_kinds: ACTOR_ARGS,
            artifact_stem: "raise_continue_v1",
        },
        RelationSpec {
            relation: RelationKind::BetContinue,
            circuit_id: bet_continue_circuit_id,
            public_input_count: BET_CONTINUE_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: BETTING_BET_PROGRAM,
            leo_function: "apply_bet_continue_v1",
            vk_mapping: "bet_continue_vk",
            effect_kind: EffectKind::Continue,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: Some(15),
            leo_argument_kinds: ACTOR_ARGS,
            artifact_stem: "bet_continue_v1",
        },
        RelationSpec {
            relation: RelationKind::FoldContinue,
            circuit_id: fold_continue_circuit_id,
            public_input_count: FOLD_CONTINUE_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: BETTING_PROGRAM,
            leo_function: "apply_fold_continue_v1",
            vk_mapping: "fold_continue_vk",
            effect_kind: EffectKind::Continue,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: Some(15),
            leo_argument_kinds: ACTOR_ARGS,
            artifact_stem: "fold_continue_v1",
        },
        RelationSpec {
            relation: RelationKind::CheckRoundAdvance,
            circuit_id: check_round_advance_circuit_id,
            public_input_count: CHECK_ROUND_ADVANCE_PUBLIC_INPUT_COUNT as u16,
            overlay: Some(OverlaySpec {
                circuit_id: round_advance_overlay_circuit_id,
                public_input_count: ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT as u16,
                vk_mapping: "round_advance_overlay_vk",
                artifact_stem: "round_advance_overlay_v2",
            }),
            leo_program: ROUND_CHECK_PROGRAM,
            leo_function: "apply_check_round_advance_v1",
            vk_mapping: "check_round_advance_vk",
            effect_kind: EffectKind::RoundAdvance,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: Some(15),
            leo_argument_kinds: ROUND_ADVANCE_ARGS,
            artifact_stem: "check_round_advance_v2",
        },
        RelationSpec {
            relation: RelationKind::CallRoundAdvance,
            circuit_id: call_round_advance_circuit_id,
            public_input_count: CALL_ROUND_ADVANCE_PUBLIC_INPUT_COUNT as u16,
            overlay: Some(OverlaySpec {
                circuit_id: call_round_advance_overlay_circuit_id,
                public_input_count: ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT as u16,
                vk_mapping: "call_round_advance_overlay_vk",
                artifact_stem: "call_round_advance_overlay_v2",
            }),
            leo_program: ROUND_CALL_PROGRAM,
            leo_function: "apply_call_round_advance_v1",
            vk_mapping: "call_round_advance_vk",
            effect_kind: EffectKind::RoundAdvance,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: Some(15),
            leo_argument_kinds: ROUND_ADVANCE_ARGS,
            artifact_stem: "call_round_advance_v2",
        },
        RelationSpec {
            relation: RelationKind::RevealComplete,
            circuit_id: reveal_complete_circuit_id,
            public_input_count: REVEAL_COMPLETE_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: BETTING_REVEAL_PROGRAM,
            leo_function: "apply_reveal_complete_v1",
            vk_mapping: "reveal_complete_vk",
            effect_kind: EffectKind::Continue,
            authority_policy: AuthorityPolicy::Permissionless,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: None,
            leo_argument_kinds: PERMISSIONLESS_ARGS,
            artifact_stem: "reveal_complete_v1",
        },
        RelationSpec {
            relation: RelationKind::FoldUncontestedTerminal,
            circuit_id: fold_uncontested_terminal_circuit_id,
            public_input_count: FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: ROUND_FOLD_PROGRAM,
            leo_function: "apply_fold_terminal_v1",
            vk_mapping: "fold_uncontested_terminal_vk",
            effect_kind: EffectKind::Terminal,
            authority_policy: AuthorityPolicy::ActorSigner,
            finality_policy: FinalityPolicy::ConfirmedOnly(
                aleo_finality::ConfirmedOperation::TerminalSettlement,
            ),
            actor_statement_index: Some(15),
            leo_argument_kinds: ACTOR_ARGS,
            artifact_stem: "fold_uncontested_terminal_v1",
        },
        RelationSpec {
            relation: RelationKind::BettingTimeoutContinue,
            circuit_id: betting_timeout_continue_circuit_id,
            public_input_count: BETTING_TIMEOUT_CONTINUE_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM,
            leo_function: "apply_timeout_continue_v1",
            vk_mapping: "timeout_continue_vk",
            effect_kind: EffectKind::Continue,
            authority_policy: AuthorityPolicy::Permissionless,
            finality_policy: FinalityPolicy::ConfirmedOnly(
                aleo_finality::ConfirmedOperation::Timeout,
            ),
            actor_statement_index: None,
            leo_argument_kinds: PERMISSIONLESS_ARGS,
            artifact_stem: "betting_timeout_continue_v1",
        },
        RelationSpec {
            relation: RelationKind::BettingTimeoutTerminal,
            circuit_id: betting_timeout_terminal_circuit_id,
            public_input_count: BETTING_TIMEOUT_TERMINAL_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM,
            leo_function: "apply_timeout_terminal_v1",
            vk_mapping: "timeout_terminal_vk",
            effect_kind: EffectKind::Terminal,
            authority_policy: AuthorityPolicy::Permissionless,
            finality_policy: FinalityPolicy::ConfirmedOnly(
                aleo_finality::ConfirmedOperation::Timeout,
            ),
            actor_statement_index: None,
            leo_argument_kinds: PERMISSIONLESS_ARGS,
            artifact_stem: "betting_timeout_terminal_v1",
        },
        RelationSpec {
            relation: RelationKind::NextHand,
            circuit_id: next_hand_circuit_id,
            public_input_count: NEXT_HAND_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: SETTLEMENT_NEXT_HAND_PROGRAM,
            leo_function: "apply_next_hand_v1",
            vk_mapping: "next_hand_vk",
            effect_kind: EffectKind::NextHand,
            authority_policy: AuthorityPolicy::TableOperator,
            finality_policy: FinalityPolicy::ConfirmedOnly(
                aleo_finality::ConfirmedOperation::NextHand,
            ),
            actor_statement_index: None,
            leo_argument_kinds: PERMISSIONLESS_ARGS,
            artifact_stem: "next_hand_v3",
        },
        RelationSpec {
            relation: RelationKind::ShowdownTerminal,
            circuit_id: showdown_terminal_circuit_id,
            public_input_count: SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM,
            leo_function: "apply_showdown_terminal_v1",
            vk_mapping: "showdown_terminal_vk",
            effect_kind: EffectKind::Terminal,
            authority_policy: AuthorityPolicy::Permissionless,
            finality_policy: FinalityPolicy::ConfirmedOnly(
                aleo_finality::ConfirmedOperation::TerminalSettlement,
            ),
            actor_statement_index: None,
            leo_argument_kinds: PERMISSIONLESS_ARGS,
            artifact_stem: "showdown_terminal_v1",
        },
        RelationSpec {
            relation: RelationKind::ShowdownReady,
            circuit_id: showdown_ready_circuit_id,
            public_input_count: SHOWDOWN_READY_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: SETTLEMENT_SHOWDOWN_READY_PROGRAM,
            leo_function: "apply_showdown_ready_v1",
            vk_mapping: "showdown_ready_vk",
            effect_kind: EffectKind::ShowdownReady,
            authority_policy: AuthorityPolicy::Permissionless,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: None,
            leo_argument_kinds: PERMISSIONLESS_ARGS,
            artifact_stem: "showdown_ready_v3",
        },
        RelationSpec {
            relation: RelationKind::ShowdownReadyRit,
            circuit_id: showdown_ready_rit_circuit_id,
            public_input_count: SHOWDOWN_READY_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM,
            leo_function: "apply_showdown_ready_rit_v1",
            vk_mapping: "showdown_ready_rit_vk",
            effect_kind: EffectKind::ShowdownReady,
            authority_policy: AuthorityPolicy::Permissionless,
            finality_policy: FinalityPolicy::BoundedAsync,
            actor_statement_index: None,
            leo_argument_kinds: PERMISSIONLESS_ARGS,
            artifact_stem: "showdown_ready_rit_v3",
        },
        RelationSpec {
            relation: RelationKind::ShowdownTerminalRit,
            circuit_id: showdown_terminal_rit_circuit_id,
            public_input_count: SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT as u16,
            overlay: None,
            leo_program: SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM,
            leo_function: "apply_showdown_terminal_rit_v1",
            vk_mapping: "showdown_terminal_rit_vk",
            effect_kind: EffectKind::Terminal,
            authority_policy: AuthorityPolicy::Permissionless,
            finality_policy: FinalityPolicy::ConfirmedOnly(
                aleo_finality::ConfirmedOperation::TerminalSettlement,
            ),
            actor_statement_index: None,
            leo_argument_kinds: PERMISSIONLESS_ARGS,
            artifact_stem: "showdown_terminal_rit_v1",
        },
    ];
    SPECS
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct KeyArtifactRef {
    pub relative_path: String,
    pub digest: Digest,
    pub byte_len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ManifestRelation {
    pub relation: RelationKind,
    pub circuit_id: Digest,
    pub public_input_count: u16,
    pub overlay_circuit_id: Option<Digest>,
    pub overlay_public_input_count: Option<u16>,
    pub leo_program: String,
    pub leo_function: String,
    pub vk_mapping: String,
    pub overlay_vk_mapping: Option<String>,
    pub proof_byte_len: u16,
    pub overlay_proof_byte_len: Option<u16>,
    pub effect_kind: EffectKind,
    pub authority_policy: AuthorityPolicy,
    pub finality_policy: FinalityPolicy,
    pub actor_statement_index: Option<u16>,
    pub leo_argument_kinds: Vec<LeoArgumentKind>,
    pub proving_key: KeyArtifactRef,
    pub verifying_key: KeyArtifactRef,
    pub overlay_proving_key: Option<KeyArtifactRef>,
    pub overlay_verifying_key: Option<KeyArtifactRef>,
    pub manifest_digest: Digest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
#[borsh(use_discriminant = true)]
#[repr(u8)]
pub enum LeoArgumentKind {
    ParentStatement = 1,
    ParentProof = 2,
    OverlayStatement = 3,
    OverlayProof = 4,
    ActorAddress = 5,
    ActorSignature = 6,
}

#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct AleoDeploymentManifest {
    pub schema_version: u16,
    pub network: String,
    pub state_program: String,
    pub state_program_digest: Digest,
    pub betting_program: String,
    pub betting_program_digest: Digest,
    pub betting_raise_program: String,
    pub betting_raise_program_digest: Digest,
    pub betting_bet_program: String,
    pub betting_bet_program_digest: Digest,
    pub betting_reveal_program: String,
    pub betting_reveal_program_digest: Digest,
    pub round_check_program: String,
    pub round_check_program_digest: Digest,
    pub round_call_program: String,
    pub round_call_program_digest: Digest,
    pub round_fold_program: String,
    pub round_fold_program_digest: Digest,
    pub settlement_timeout_continue_program: String,
    pub settlement_timeout_continue_program_digest: Digest,
    pub settlement_timeout_terminal_program: String,
    pub settlement_timeout_terminal_program_digest: Digest,
    pub settlement_next_hand_program: String,
    pub settlement_next_hand_program_digest: Digest,
    pub settlement_showdown_ready_program: String,
    pub settlement_showdown_ready_program_digest: Digest,
    pub settlement_showdown_ready_rit_program: String,
    pub settlement_showdown_ready_rit_program_digest: Digest,
    pub settlement_showdown_terminal_program: String,
    pub settlement_showdown_terminal_program_digest: Digest,
    pub settlement_showdown_terminal_rit_program: String,
    pub settlement_showdown_terminal_rit_program_digest: Digest,
    pub relations: Vec<ManifestRelation>,
}

#[derive(Debug, Clone)]
pub struct AuthenticatedDeploymentRegistry {
    manifest: AleoDeploymentManifest,
    artifact_digest: Digest,
    keys_root: PathBuf,
    relations: BTreeMap<RelationKind, AuthenticatedRelationDeployment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedKeyArtifact {
    pub path: PathBuf,
    pub digest: Digest,
    pub bytes: Vec<u8>,
}

/// The small, authenticated subset of a relation's key material needed to
/// initialize Leo verifier mappings. This deliberately excludes proving keys:
/// bootstrap never proves and must not read multi-gigabyte PK files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapVerifyingKeys {
    pub verifying_key: AuthenticatedKeyArtifact,
    pub overlay_verifying_key: Option<AuthenticatedKeyArtifact>,
}

/// Loads and authenticates only the verifying keys referenced by a manifest.
/// Full backend startup must use [`AuthenticatedDeploymentRegistry::load`],
/// which additionally authenticates every proving key.
pub fn load_bootstrap_verifying_keys(
    manifest: &AleoDeploymentManifest,
    keys_root: impl AsRef<Path>,
) -> Result<BTreeMap<RelationKind, BootstrapVerifyingKeys>> {
    manifest.validate_shape()?;
    let keys_root = keys_root.as_ref().canonicalize()?;
    let mut keys = BTreeMap::new();
    for relation in &manifest.relations {
        let verifying_key =
            load_key_ref(&keys_root, &relation.verifying_key, MAX_VERIFYING_KEY_BYTES)?;
        let overlay_verifying_key = relation
            .overlay_verifying_key
            .as_ref()
            .map(|key| load_key_ref(&keys_root, key, MAX_VERIFYING_KEY_BYTES))
            .transpose()?;
        keys.insert(
            relation.relation,
            BootstrapVerifyingKeys {
                verifying_key,
                overlay_verifying_key,
            },
        );
    }
    Ok(keys)
}

impl AleoDeploymentManifest {
    /// Rebinds already-authenticated key references to the current canonical
    /// program split. This avoids rereading multi-gigabyte proving keys when
    /// only the verifier-program layout changes.
    pub fn rebind_authenticated_relations(mut relations: Vec<ManifestRelation>) -> Result<Self> {
        for relation in &mut relations {
            let spec = relation_specs()
                .iter()
                .find(|spec| spec.relation == relation.relation)
                .ok_or(DeploymentError::UnknownRelation(relation.relation))?;
            relation.leo_program = spec.leo_program.into();
            relation.leo_function = spec.leo_function.into();
            relation.vk_mapping = spec.vk_mapping.into();
            relation.overlay_vk_mapping = spec.overlay.map(|overlay| overlay.vk_mapping.into());
            relation.manifest_digest = relation_manifest_digest(relation)?;
        }
        let [
            state,
            betting,
            betting_raise,
            betting_bet,
            betting_reveal,
            round_check,
            round_call,
            round_fold,
            settlement_timeout_continue,
            settlement_timeout_terminal,
            settlement_next_hand,
            settlement_showdown_ready,
            settlement_showdown_ready_rit,
            settlement_showdown_terminal,
            settlement_showdown_terminal_rit,
        ] = canonical_program_artifacts()?;
        let manifest = Self {
            schema_version: DEPLOYMENT_MANIFEST_SCHEMA_VERSION,
            network: DEPLOYMENT_NETWORK.into(),
            state_program: STATE_PROGRAM.into(),
            state_program_digest: state.digest,
            betting_program: BETTING_PROGRAM.into(),
            betting_program_digest: betting.digest,
            betting_raise_program: BETTING_RAISE_PROGRAM.into(),
            betting_raise_program_digest: betting_raise.digest,
            betting_bet_program: BETTING_BET_PROGRAM.into(),
            betting_bet_program_digest: betting_bet.digest,
            betting_reveal_program: BETTING_REVEAL_PROGRAM.into(),
            betting_reveal_program_digest: betting_reveal.digest,
            round_check_program: ROUND_CHECK_PROGRAM.into(),
            round_check_program_digest: round_check.digest,
            round_call_program: ROUND_CALL_PROGRAM.into(),
            round_call_program_digest: round_call.digest,
            round_fold_program: ROUND_FOLD_PROGRAM.into(),
            round_fold_program_digest: round_fold.digest,
            settlement_timeout_continue_program: SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM.into(),
            settlement_timeout_continue_program_digest: settlement_timeout_continue.digest,
            settlement_timeout_terminal_program: SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM.into(),
            settlement_timeout_terminal_program_digest: settlement_timeout_terminal.digest,
            settlement_next_hand_program: SETTLEMENT_NEXT_HAND_PROGRAM.into(),
            settlement_next_hand_program_digest: settlement_next_hand.digest,
            settlement_showdown_ready_program: SETTLEMENT_SHOWDOWN_READY_PROGRAM.into(),
            settlement_showdown_ready_program_digest: settlement_showdown_ready.digest,
            settlement_showdown_ready_rit_program: SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM.into(),
            settlement_showdown_ready_rit_program_digest: settlement_showdown_ready_rit.digest,
            settlement_showdown_terminal_program: SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM.into(),
            settlement_showdown_terminal_program_digest: settlement_showdown_terminal.digest,
            settlement_showdown_terminal_rit_program: SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM
                .into(),
            settlement_showdown_terminal_rit_program_digest: settlement_showdown_terminal_rit
                .digest,
            relations,
        };
        manifest.validate_shape()?;
        Ok(manifest)
    }

    pub fn from_key_directory(keys_root: impl AsRef<Path>) -> Result<Self> {
        Self::from_key_directory_for_relations(
            keys_root,
            relation_specs().iter().map(|spec| spec.relation),
        )
    }

    pub fn from_product_key_directory(keys_root: impl AsRef<Path>) -> Result<Self> {
        Self::from_key_directory_for_relations(keys_root, PRODUCT_RELATIONS.iter().copied())
    }

    pub fn from_key_directory_for_relations(
        keys_root: impl AsRef<Path>,
        selected: impl IntoIterator<Item = RelationKind>,
    ) -> Result<Self> {
        let keys_root = keys_root.as_ref();
        let mut selected = selected.into_iter().collect::<Vec<_>>();
        selected.sort();
        selected.dedup();
        if selected.is_empty() {
            return Err(DeploymentError::Invalid(
                "deployment must contain at least one relation".into(),
            ));
        }
        let [
            state_program,
            betting_program,
            betting_raise_program,
            betting_bet_program,
            betting_reveal_program,
            round_check_program,
            round_call_program,
            round_fold_program,
            settlement_timeout_continue_program,
            settlement_timeout_terminal_program,
            settlement_next_hand_program,
            settlement_showdown_ready_program,
            settlement_showdown_ready_rit_program,
            settlement_showdown_terminal_program,
            settlement_showdown_terminal_rit_program,
        ] = canonical_program_artifacts()?;
        let mut relations = Vec::with_capacity(selected.len());
        for relation in selected {
            let spec = relation_specs()
                .iter()
                .find(|spec| spec.relation == relation)
                .ok_or(DeploymentError::UnknownRelation(relation))?;
            relations.push(build_relation(spec, keys_root)?);
        }
        let manifest = Self {
            schema_version: DEPLOYMENT_MANIFEST_SCHEMA_VERSION,
            network: DEPLOYMENT_NETWORK.into(),
            state_program: STATE_PROGRAM.into(),
            state_program_digest: state_program.digest,
            betting_program: BETTING_PROGRAM.into(),
            betting_program_digest: betting_program.digest,
            betting_raise_program: BETTING_RAISE_PROGRAM.into(),
            betting_raise_program_digest: betting_raise_program.digest,
            betting_bet_program: BETTING_BET_PROGRAM.into(),
            betting_bet_program_digest: betting_bet_program.digest,
            betting_reveal_program: BETTING_REVEAL_PROGRAM.into(),
            betting_reveal_program_digest: betting_reveal_program.digest,
            round_check_program: ROUND_CHECK_PROGRAM.into(),
            round_check_program_digest: round_check_program.digest,
            round_call_program: ROUND_CALL_PROGRAM.into(),
            round_call_program_digest: round_call_program.digest,
            round_fold_program: ROUND_FOLD_PROGRAM.into(),
            round_fold_program_digest: round_fold_program.digest,
            settlement_timeout_continue_program: SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM.into(),
            settlement_timeout_continue_program_digest: settlement_timeout_continue_program.digest,
            settlement_timeout_terminal_program: SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM.into(),
            settlement_timeout_terminal_program_digest: settlement_timeout_terminal_program.digest,
            settlement_next_hand_program: SETTLEMENT_NEXT_HAND_PROGRAM.into(),
            settlement_next_hand_program_digest: settlement_next_hand_program.digest,
            settlement_showdown_ready_program: SETTLEMENT_SHOWDOWN_READY_PROGRAM.into(),
            settlement_showdown_ready_program_digest: settlement_showdown_ready_program.digest,
            settlement_showdown_ready_rit_program: SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM.into(),
            settlement_showdown_ready_rit_program_digest: settlement_showdown_ready_rit_program
                .digest,
            settlement_showdown_terminal_program: SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM.into(),
            settlement_showdown_terminal_program_digest: settlement_showdown_terminal_program
                .digest,
            settlement_showdown_terminal_rit_program: SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM
                .into(),
            settlement_showdown_terminal_rit_program_digest:
                settlement_showdown_terminal_rit_program.digest,
            relations,
        };
        manifest.validate_shape()?;
        Ok(manifest)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate_shape()?;
        let bytes =
            borsh::to_vec(self).map_err(|error| DeploymentError::Encoding(error.to_string()))?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(DeploymentError::Invalid(
                "deployment manifest is too large".into(),
            ));
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.is_empty() || bytes.len() > MAX_MANIFEST_BYTES {
            return Err(DeploymentError::Invalid(
                "deployment manifest byte length is invalid".into(),
            ));
        }
        let manifest = Self::try_from_slice(bytes)
            .map_err(|error| DeploymentError::Encoding(error.to_string()))?;
        manifest.validate_shape()?;
        Ok(manifest)
    }

    pub fn artifact_digest(&self) -> Result<Digest> {
        Ok(domain_digest(ARTIFACT_DIGEST_DOMAIN, &self.encode()?))
    }

    fn validate_shape(&self) -> Result<()> {
        let [
            state_program,
            betting_program,
            betting_raise_program,
            betting_bet_program,
            betting_reveal_program,
            round_check_program,
            round_call_program,
            round_fold_program,
            settlement_timeout_continue_program,
            settlement_timeout_terminal_program,
            settlement_next_hand_program,
            settlement_showdown_ready_program,
            settlement_showdown_ready_rit_program,
            settlement_showdown_terminal_program,
            settlement_showdown_terminal_rit_program,
        ] = canonical_program_artifacts()?;
        if self.schema_version != DEPLOYMENT_MANIFEST_SCHEMA_VERSION
            || self.network != DEPLOYMENT_NETWORK
            || self.state_program != STATE_PROGRAM
            || self.state_program_digest != state_program.digest
            || self.betting_program != BETTING_PROGRAM
            || self.betting_program_digest != betting_program.digest
            || self.betting_raise_program != BETTING_RAISE_PROGRAM
            || self.betting_raise_program_digest != betting_raise_program.digest
            || self.betting_bet_program != BETTING_BET_PROGRAM
            || self.betting_bet_program_digest != betting_bet_program.digest
            || self.betting_reveal_program != BETTING_REVEAL_PROGRAM
            || self.betting_reveal_program_digest != betting_reveal_program.digest
            || self.round_check_program != ROUND_CHECK_PROGRAM
            || self.round_check_program_digest != round_check_program.digest
            || self.round_call_program != ROUND_CALL_PROGRAM
            || self.round_call_program_digest != round_call_program.digest
            || self.round_fold_program != ROUND_FOLD_PROGRAM
            || self.round_fold_program_digest != round_fold_program.digest
            || self.settlement_timeout_continue_program != SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM
            || self.settlement_timeout_continue_program_digest
                != settlement_timeout_continue_program.digest
            || self.settlement_timeout_terminal_program != SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM
            || self.settlement_timeout_terminal_program_digest
                != settlement_timeout_terminal_program.digest
            || self.settlement_next_hand_program != SETTLEMENT_NEXT_HAND_PROGRAM
            || self.settlement_next_hand_program_digest != settlement_next_hand_program.digest
            || self.settlement_showdown_ready_program != SETTLEMENT_SHOWDOWN_READY_PROGRAM
            || self.settlement_showdown_ready_program_digest
                != settlement_showdown_ready_program.digest
            || self.settlement_showdown_ready_rit_program != SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM
            || self.settlement_showdown_ready_rit_program_digest
                != settlement_showdown_ready_rit_program.digest
            || self.settlement_showdown_terminal_program != SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM
            || self.settlement_showdown_terminal_program_digest
                != settlement_showdown_terminal_program.digest
            || self.settlement_showdown_terminal_rit_program
                != SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM
            || self.settlement_showdown_terminal_rit_program_digest
                != settlement_showdown_terminal_rit_program.digest
            || self.relations.is_empty()
            || self.relations.len() > relation_specs().len()
        {
            return Err(DeploymentError::Invalid(
                "deployment header or relation count is not canonical".into(),
            ));
        }
        let mut seen = BTreeMap::new();
        for relation in &self.relations {
            if seen.insert(relation.relation, ()).is_some() {
                return Err(DeploymentError::Invalid(
                    "duplicate deployed relation".into(),
                ));
            }
            validate_relation_metadata(relation)?;
        }
        Ok(())
    }
}

impl AuthenticatedDeploymentRegistry {
    pub fn load(
        manifest_path: impl AsRef<Path>,
        keys_root: impl AsRef<Path>,
        expected_artifact_digest: Digest,
    ) -> Result<Self> {
        let bytes = fs::read(manifest_path)?;
        if bytes.is_empty() || bytes.len() > MAX_MANIFEST_BYTES {
            return Err(DeploymentError::Invalid(
                "deployment manifest byte length is invalid".into(),
            ));
        }
        let artifact_digest = domain_digest(ARTIFACT_DIGEST_DOMAIN, &bytes);
        if artifact_digest != expected_artifact_digest {
            return Err(DeploymentError::DigestMismatch {
                path: PathBuf::from("deployment-manifest"),
            });
        }
        let manifest = AleoDeploymentManifest::decode(&bytes)?;
        let keys_root = keys_root.as_ref().canonicalize()?;
        let mut relations = BTreeMap::new();
        for relation in &manifest.relations {
            validate_key_ref(&keys_root, &relation.proving_key, MAX_PROVING_KEY_BYTES)?;
            validate_key_ref(&keys_root, &relation.verifying_key, MAX_VERIFYING_KEY_BYTES)?;
            if let Some(key) = &relation.overlay_proving_key {
                validate_key_ref(&keys_root, key, MAX_PROVING_KEY_BYTES)?;
            }
            if let Some(key) = &relation.overlay_verifying_key {
                validate_key_ref(&keys_root, key, MAX_VERIFYING_KEY_BYTES)?;
            }
            let deployment = AuthenticatedRelationDeployment {
                relation: relation.relation,
                parent: RelationBinding {
                    circuit_id: relation.circuit_id,
                    manifest_digest: relation.manifest_digest,
                    public_input_count: relation.public_input_count,
                },
                overlay: relation
                    .overlay_circuit_id
                    .map(|circuit_id| RelationBinding {
                        circuit_id,
                        manifest_digest: relation.manifest_digest,
                        public_input_count: relation
                            .overlay_public_input_count
                            .expect("validated overlay public input count"),
                    }),
                leo_program: relation.leo_program.clone(),
                leo_function: relation.leo_function.clone(),
                effect_kind: relation.effect_kind,
                authority_policy: relation.authority_policy,
                finality_policy: relation.finality_policy,
                actor_statement_index: relation.actor_statement_index,
                execution_argument_kinds: relation
                    .leo_argument_kinds
                    .iter()
                    .map(|kind| match kind {
                        LeoArgumentKind::ParentStatement => {
                            AleoExecutionArgumentKind::ParentStatement
                        }
                        LeoArgumentKind::ParentProof => AleoExecutionArgumentKind::ParentProof,
                        LeoArgumentKind::OverlayStatement => {
                            AleoExecutionArgumentKind::OverlayStatement
                        }
                        LeoArgumentKind::OverlayProof => AleoExecutionArgumentKind::OverlayProof,
                        LeoArgumentKind::ActorAddress => AleoExecutionArgumentKind::ActorAddress,
                        LeoArgumentKind::ActorSignature => {
                            AleoExecutionArgumentKind::ActorSignature
                        }
                    })
                    .collect(),
                artifact_digest,
            };
            deployment
                .validate()
                .map_err(|error| DeploymentError::Invalid(error.to_string()))?;
            relations.insert(relation.relation, deployment);
        }
        Ok(Self {
            manifest,
            artifact_digest,
            keys_root,
            relations,
        })
    }

    pub fn manifest(&self) -> &AleoDeploymentManifest {
        &self.manifest
    }

    pub const fn artifact_digest(&self) -> Digest {
        self.artifact_digest
    }

    pub fn load_proving_key(&self, relation: RelationKind) -> Result<AuthenticatedKeyArtifact> {
        let entry = self.manifest_relation(relation)?;
        load_key_ref(&self.keys_root, &entry.proving_key, MAX_PROVING_KEY_BYTES)
    }

    pub fn load_verifying_key(&self, relation: RelationKind) -> Result<AuthenticatedKeyArtifact> {
        let entry = self.manifest_relation(relation)?;
        load_key_ref(
            &self.keys_root,
            &entry.verifying_key,
            MAX_VERIFYING_KEY_BYTES,
        )
    }

    pub fn load_overlay_proving_key(
        &self,
        relation: RelationKind,
    ) -> Result<Option<AuthenticatedKeyArtifact>> {
        let entry = self.manifest_relation(relation)?;
        entry
            .overlay_proving_key
            .as_ref()
            .map(|key| load_key_ref(&self.keys_root, key, MAX_PROVING_KEY_BYTES))
            .transpose()
    }

    pub fn load_overlay_verifying_key(
        &self,
        relation: RelationKind,
    ) -> Result<Option<AuthenticatedKeyArtifact>> {
        let entry = self.manifest_relation(relation)?;
        entry
            .overlay_verifying_key
            .as_ref()
            .map(|key| load_key_ref(&self.keys_root, key, MAX_VERIFYING_KEY_BYTES))
            .transpose()
    }

    fn manifest_relation(&self, relation: RelationKind) -> Result<&ManifestRelation> {
        self.manifest
            .relations
            .iter()
            .find(|entry| entry.relation == relation)
            .ok_or(DeploymentError::UnknownRelation(relation))
    }
}

impl DeploymentRegistry for AuthenticatedDeploymentRegistry {
    fn relation(
        &self,
        relation: RelationKind,
    ) -> std::result::Result<AuthenticatedRelationDeployment, String> {
        self.relations
            .get(&relation)
            .cloned()
            .ok_or_else(|| DeploymentError::UnknownRelation(relation).to_string())
    }
}

fn build_relation(spec: &RelationSpec, keys_root: &Path) -> Result<ManifestRelation> {
    let proving_key = build_key_ref(keys_root, &format!("{}.pk", spec.artifact_stem))?;
    let verifying_key = build_key_ref(keys_root, &format!("{}.vk", spec.artifact_stem))?;
    let (
        overlay_circuit_id,
        overlay_public_input_count,
        overlay_vk_mapping,
        overlay_proving_key,
        overlay_verifying_key,
    ) = if let Some(overlay) = spec.overlay {
        (
            Some(field_digest((overlay.circuit_id)())?),
            Some(overlay.public_input_count),
            Some(overlay.vk_mapping.into()),
            Some(build_key_ref(
                keys_root,
                &format!("{}.pk", overlay.artifact_stem),
            )?),
            Some(build_key_ref(
                keys_root,
                &format!("{}.vk", overlay.artifact_stem),
            )?),
        )
    } else {
        (None, None, None, None, None)
    };
    let mut relation = ManifestRelation {
        relation: spec.relation,
        circuit_id: field_digest((spec.circuit_id)())?,
        public_input_count: spec.public_input_count,
        overlay_circuit_id,
        overlay_public_input_count,
        leo_program: spec.leo_program.into(),
        leo_function: spec.leo_function.into(),
        vk_mapping: spec.vk_mapping.into(),
        overlay_vk_mapping,
        proof_byte_len: aleo_coordinator::ALEO_VARUNA_PROOF_BYTES as u16,
        overlay_proof_byte_len: spec
            .overlay
            .map(|_| aleo_coordinator::ALEO_VARUNA_PROOF_BYTES as u16),
        effect_kind: spec.effect_kind,
        authority_policy: spec.authority_policy,
        finality_policy: spec.finality_policy,
        actor_statement_index: spec.actor_statement_index,
        leo_argument_kinds: spec.leo_argument_kinds.to_vec(),
        proving_key,
        verifying_key,
        overlay_proving_key,
        overlay_verifying_key,
        manifest_digest: [0; 32],
    };
    relation.manifest_digest = relation_manifest_digest(&relation)?;
    validate_relation_metadata(&relation)?;
    Ok(relation)
}

fn validate_relation_metadata(relation: &ManifestRelation) -> Result<()> {
    let spec = relation_specs()
        .iter()
        .find(|spec| spec.relation == relation.relation)
        .ok_or(DeploymentError::UnknownRelation(relation.relation))?;
    let expected_overlay = spec
        .overlay
        .map(|overlay| field_digest((overlay.circuit_id)()))
        .transpose()?;
    if relation.circuit_id != field_digest((spec.circuit_id)())?
        || relation.public_input_count != spec.public_input_count
        || relation.overlay_circuit_id != expected_overlay
        || relation.overlay_public_input_count
            != spec.overlay.map(|overlay| overlay.public_input_count)
        || relation.leo_program != spec.leo_program
        || relation.leo_function != spec.leo_function
        || relation.vk_mapping != spec.vk_mapping
        || relation.overlay_vk_mapping.as_deref() != spec.overlay.map(|overlay| overlay.vk_mapping)
        || relation.proof_byte_len != aleo_coordinator::ALEO_VARUNA_PROOF_BYTES as u16
        || relation.overlay_proof_byte_len
            != spec
                .overlay
                .map(|_| aleo_coordinator::ALEO_VARUNA_PROOF_BYTES as u16)
        || relation.effect_kind != spec.effect_kind
        || relation.authority_policy != spec.authority_policy
        || relation.finality_policy != spec.finality_policy
        || relation.actor_statement_index != spec.actor_statement_index
        || relation.leo_argument_kinds != spec.leo_argument_kinds
        || relation.overlay_proving_key.is_some() != spec.overlay.is_some()
        || relation.overlay_verifying_key.is_some() != spec.overlay.is_some()
        || relation.manifest_digest != relation_manifest_digest(relation)?
        || relation.manifest_digest == [0; 32]
    {
        return Err(DeploymentError::Invalid(format!(
            "relation {:?} differs from the compiled Aleo deployment specification",
            relation.relation
        )));
    }
    for key in [
        Some(&relation.proving_key),
        Some(&relation.verifying_key),
        relation.overlay_proving_key.as_ref(),
        relation.overlay_verifying_key.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        validate_relative_path(&key.relative_path)?;
        if key.digest == [0; 32] || key.byte_len == 0 {
            return Err(DeploymentError::Invalid(
                "key artifact reference is incomplete".into(),
            ));
        }
    }
    Ok(())
}

fn relation_manifest_digest(relation: &ManifestRelation) -> Result<Digest> {
    let [
        state_program,
        betting_program,
        betting_raise_program,
        betting_bet_program,
        betting_reveal_program,
        round_check_program,
        round_call_program,
        round_fold_program,
        settlement_timeout_continue_program,
        settlement_timeout_terminal_program,
        settlement_next_hand_program,
        settlement_showdown_ready_program,
        settlement_showdown_ready_rit_program,
        settlement_showdown_terminal_program,
        settlement_showdown_terminal_rit_program,
    ] = canonical_program_artifacts()?;
    let mut fields = vec![
        ConsoleField::<MainnetV0>::new_domain_separator(MANIFEST_DIGEST_DOMAIN),
        NativeField::from_u16(DEPLOYMENT_MANIFEST_SCHEMA_VERSION),
        NativeField::from_u8(relation.relation as u8),
        field_from_digest(relation.circuit_id)?,
        NativeField::from_u16(relation.public_input_count),
        relation
            .overlay_circuit_id
            .map(field_from_digest)
            .transpose()?
            .unwrap_or_else(|| NativeField::from_u64(0)),
        NativeField::from_u16(relation.overlay_public_input_count.unwrap_or(0)),
        ConsoleField::new_domain_separator(&relation.leo_program),
        ConsoleField::new_domain_separator(&relation.leo_function),
        ConsoleField::new_domain_separator(&relation.vk_mapping),
        relation
            .overlay_vk_mapping
            .as_deref()
            .map(ConsoleField::new_domain_separator)
            .unwrap_or_else(|| NativeField::from_u64(0)),
        NativeField::from_u16(relation.proof_byte_len),
        NativeField::from_u16(relation.overlay_proof_byte_len.unwrap_or(0)),
        NativeField::from_u8(relation.effect_kind as u8),
        NativeField::from_u8(relation.authority_policy as u8),
        NativeField::from_u8(match relation.finality_policy {
            FinalityPolicy::BoundedAsync => 1,
            FinalityPolicy::ConfirmedOnly(_) => 2,
        }),
        NativeField::from_u8(match relation.finality_policy {
            FinalityPolicy::BoundedAsync => 0,
            FinalityPolicy::ConfirmedOnly(operation) => confirmed_operation_code(operation),
        }),
        NativeField::from_u16(relation.actor_statement_index.unwrap_or(0)),
        NativeField::from_u16(
            relation
                .leo_argument_kinds
                .len()
                .try_into()
                .map_err(|_| DeploymentError::Invalid("too many Leo arguments".into()))?,
        ),
    ];
    append_digest_fields(&mut fields, &state_program.digest);
    append_digest_fields(&mut fields, &betting_program.digest);
    append_digest_fields(&mut fields, &betting_raise_program.digest);
    append_digest_fields(&mut fields, &betting_bet_program.digest);
    append_digest_fields(&mut fields, &betting_reveal_program.digest);
    append_digest_fields(&mut fields, &round_check_program.digest);
    append_digest_fields(&mut fields, &round_call_program.digest);
    append_digest_fields(&mut fields, &round_fold_program.digest);
    append_digest_fields(&mut fields, &settlement_timeout_continue_program.digest);
    append_digest_fields(&mut fields, &settlement_timeout_terminal_program.digest);
    append_digest_fields(&mut fields, &settlement_next_hand_program.digest);
    append_digest_fields(&mut fields, &settlement_showdown_ready_program.digest);
    append_digest_fields(&mut fields, &settlement_showdown_ready_rit_program.digest);
    append_digest_fields(&mut fields, &settlement_showdown_terminal_program.digest);
    append_digest_fields(
        &mut fields,
        &settlement_showdown_terminal_rit_program.digest,
    );
    fields.extend(
        relation
            .leo_argument_kinds
            .iter()
            .map(|kind| NativeField::from_u8(*kind as u8)),
    );
    append_key_fields(&mut fields, &relation.proving_key);
    append_key_fields(&mut fields, &relation.verifying_key);
    append_optional_key_fields(&mut fields, relation.overlay_proving_key.as_ref());
    append_optional_key_fields(&mut fields, relation.overlay_verifying_key.as_ref());
    let digest = MainnetV0::hash_psd8(&fields)
        .map_err(|error| DeploymentError::Invalid(error.to_string()))?;
    field_digest(digest)
}

fn append_digest_fields(fields: &mut Vec<NativeField>, digest: &Digest) {
    for chunk in digest.chunks_exact(8) {
        fields.push(NativeField::from_u64(u64::from_le_bytes(
            chunk.try_into().expect("eight byte digest chunk"),
        )));
    }
}

fn confirmed_operation_code(operation: aleo_finality::ConfirmedOperation) -> u8 {
    match operation {
        aleo_finality::ConfirmedOperation::Timeout => 1,
        aleo_finality::ConfirmedOperation::TerminalSettlement => 2,
        aleo_finality::ConfirmedOperation::CustodyRelease => 3,
        aleo_finality::ConfirmedOperation::Withdrawal => 4,
        aleo_finality::ConfirmedOperation::NextHand => 5,
    }
}

fn append_key_fields(fields: &mut Vec<NativeField>, key: &KeyArtifactRef) {
    fields.push(ConsoleField::new_domain_separator(&key.relative_path));
    fields.push(NativeField::from_u64(key.byte_len));
    append_digest_fields(fields, &key.digest);
}

fn append_optional_key_fields(fields: &mut Vec<NativeField>, key: Option<&KeyArtifactRef>) {
    if let Some(key) = key {
        fields.push(NativeField::from_u8(1));
        append_key_fields(fields, key);
    } else {
        fields.push(NativeField::from_u8(0));
    }
}

fn field_digest(field: NativeField) -> Result<Digest> {
    let bytes = field
        .to_bytes_le()
        .map_err(|error| DeploymentError::Invalid(error.to_string()))?;
    bytes
        .try_into()
        .map_err(|_| DeploymentError::Invalid("Aleo field encoding is not 32 bytes".into()))
}

fn field_from_digest(digest: Digest) -> Result<NativeField> {
    NativeField::from_bytes_le(&digest)
        .map_err(|error| DeploymentError::Invalid(format!("invalid Aleo field digest: {error}")))
}

fn build_key_ref(keys_root: &Path, relative_path: &str) -> Result<KeyArtifactRef> {
    validate_relative_path(relative_path)?;
    let path = keys_root.join(relative_path);
    let metadata = fs::metadata(&path)?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(DeploymentError::Invalid(format!(
            "key artifact {} is empty or not a file",
            path.display()
        )));
    }
    let max = if relative_path.ends_with(".pk") {
        MAX_PROVING_KEY_BYTES
    } else {
        MAX_VERIFYING_KEY_BYTES
    };
    if metadata.len() > max as u64 {
        return Err(DeploymentError::Invalid(format!(
            "key artifact {} exceeds its size limit",
            path.display()
        )));
    }
    Ok(KeyArtifactRef {
        relative_path: relative_path.into(),
        digest: file_digest(&path)?,
        byte_len: metadata.len(),
    })
}

fn validate_key_ref(keys_root: &Path, key: &KeyArtifactRef, max: usize) -> Result<PathBuf> {
    validate_relative_path(&key.relative_path)?;
    let path = keys_root.join(&key.relative_path).canonicalize()?;
    if !path.starts_with(keys_root) {
        return Err(DeploymentError::Invalid(
            "key artifact escapes the authenticated key directory".into(),
        ));
    }
    let metadata = fs::metadata(&path)?;
    if !metadata.is_file()
        || metadata.len() != key.byte_len
        || metadata.len() == 0
        || metadata.len() > max as u64
    {
        return Err(DeploymentError::Invalid(format!(
            "key artifact {} has a non-canonical size",
            path.display()
        )));
    }
    if file_digest(&path)? != key.digest {
        return Err(DeploymentError::DigestMismatch { path });
    }
    Ok(path)
}

fn load_key_ref(
    keys_root: &Path,
    key: &KeyArtifactRef,
    max: usize,
) -> Result<AuthenticatedKeyArtifact> {
    let path = validate_key_ref(keys_root, key, max)?;
    let bytes = fs::read(&path)?;
    Ok(AuthenticatedKeyArtifact {
        path,
        digest: key.digest,
        bytes,
    })
}

fn validate_relative_path(path: &str) -> Result<()> {
    let path = Path::new(path);
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(DeploymentError::Invalid(
            "artifact path must be a normalized relative path".into(),
        ));
    }
    Ok(())
}

fn file_digest(path: &Path) -> Result<Digest> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut hasher = Blake2b512::new();
    hasher.update(ARTIFACT_DIGEST_DOMAIN);
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut output = [0u8; 32];
    output.copy_from_slice(&digest[..32]);
    Ok(output)
}

fn domain_digest(domain: &[u8], bytes: &[u8]) -> Digest {
    let mut hasher = Blake2b512::new();
    hasher.update(domain);
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut output = [0u8; 32];
    output.copy_from_slice(&digest[..32]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use snarkvm_synthesizer_program::Program;
    use std::{
        str::FromStr,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "zgame_aleo_deployment_{name}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos()
        ))
    }

    fn write_test_keys(root: &Path) {
        fs::create_dir_all(root).expect("create key directory");
        for spec in relation_specs() {
            fs::write(
                root.join(format!("{}.pk", spec.artifact_stem)),
                format!("pre-generated proving key for {:?}", spec.relation),
            )
            .expect("write test proving key");
            fs::write(
                root.join(format!("{}.vk", spec.artifact_stem)),
                format!("pre-generated verifying key for {:?}", spec.relation),
            )
            .expect("write test verifying key");
            if let Some(overlay) = spec.overlay {
                fs::write(
                    root.join(format!("{}.pk", overlay.artifact_stem)),
                    b"pre-generated overlay proving key",
                )
                .expect("write overlay proving key");
                fs::write(
                    root.join(format!("{}.vk", overlay.artifact_stem)),
                    b"pre-generated overlay verifying key",
                )
                .expect("write overlay verifying key");
            }
        }
    }

    #[test]
    fn canonical_program_bundle_is_parseable_ordered_and_digest_bound() {
        let programs = canonical_program_artifacts().unwrap();
        assert_eq!(programs.len(), 15);
        assert_eq!(programs[0].program_id, STATE_PROGRAM);
        assert_eq!(programs[1].program_id, BETTING_PROGRAM);
        for (index, program) in programs.iter().enumerate() {
            assert_ne!(program.digest, [0; 32]);
            assert!(
                program
                    .source
                    .contains("constructor:\n    assert.eq edition 0u16;")
            );
            let parsed = Program::<MainnetV0>::from_str(&program.source).unwrap();
            if index == 0 {
                assert!(parsed.imports().is_empty());
            } else {
                assert_eq!(
                    parsed
                        .imports()
                        .keys()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>(),
                    [STATE_PROGRAM.to_owned()]
                );
            }
        }

        let root = temp_root("program-digest");
        let keys = root.join("keys");
        write_test_keys(&keys);
        let manifest = AleoDeploymentManifest::from_product_key_directory(&keys).unwrap();
        assert_eq!(manifest.state_program_digest, programs[0].digest);
        assert_eq!(manifest.betting_program_digest, programs[1].digest);
        assert_eq!(
            manifest.settlement_showdown_terminal_rit_program_digest,
            programs[14].digest
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn server_settlement_program_is_parseable_and_stable() {
        let parsed = Program::<MainnetV0>::from_str(SERVER_SETTLEMENT_PROGRAM_SOURCE).unwrap();
        assert_eq!(parsed.id().to_string(), SERVER_SETTLEMENT_PROGRAM);
        assert!(SERVER_SETTLEMENT_PROGRAM_SOURCE.contains("settle_v1"));
    }

    #[test]
    fn compiled_specs_match_rust_and_leo_abi() {
        let betting_source = BETTING_PROGRAM_SOURCE;
        let betting_raise_source = BETTING_RAISE_PROGRAM_SOURCE;
        let betting_bet_source = BETTING_BET_PROGRAM_SOURCE;
        let betting_reveal_source = BETTING_REVEAL_PROGRAM_SOURCE;
        let state_source = include_str!("../../aleo-varuna/leo/zgame_poker_state_v1.aleo");
        let round_check_source = ROUND_CHECK_PROGRAM_SOURCE;
        let round_call_source = ROUND_CALL_PROGRAM_SOURCE;
        let round_fold_source = ROUND_FOLD_PROGRAM_SOURCE;
        let settlement_timeout_continue_source = SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM_SOURCE;
        let settlement_timeout_terminal_source = SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM_SOURCE;
        let settlement_next_hand_source = SETTLEMENT_NEXT_HAND_PROGRAM_SOURCE;
        let settlement_showdown_ready_source = SETTLEMENT_SHOWDOWN_READY_PROGRAM_SOURCE;
        let settlement_showdown_ready_rit_source = SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM_SOURCE;
        let settlement_showdown_terminal_source = SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM_SOURCE;
        let settlement_showdown_terminal_rit_source =
            SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM_SOURCE;
        Program::<MainnetV0>::from_str(betting_source).expect("parse betting program");
        Program::<MainnetV0>::from_str(betting_raise_source).expect("parse betting raise program");
        Program::<MainnetV0>::from_str(betting_bet_source).expect("parse betting bet program");
        Program::<MainnetV0>::from_str(betting_reveal_source)
            .expect("parse betting reveal program");
        Program::<MainnetV0>::from_str(state_source).expect("parse state program");
        Program::<MainnetV0>::from_str(round_check_source).expect("parse round check program");
        Program::<MainnetV0>::from_str(round_call_source).expect("parse round call program");
        Program::<MainnetV0>::from_str(round_fold_source).expect("parse round fold program");
        for source in [
            settlement_timeout_continue_source,
            settlement_timeout_terminal_source,
            settlement_next_hand_source,
            settlement_showdown_ready_source,
            settlement_showdown_ready_rit_source,
            settlement_showdown_terminal_source,
            settlement_showdown_terminal_rit_source,
        ] {
            Program::<MainnetV0>::from_str(source).expect("parse settlement verifier program");
        }

        assert_eq!(relation_specs().len(), 16);
        for spec in relation_specs() {
            let verifier_source = match spec.leo_program {
                BETTING_PROGRAM => betting_source,
                BETTING_RAISE_PROGRAM => betting_raise_source,
                BETTING_BET_PROGRAM => betting_bet_source,
                BETTING_REVEAL_PROGRAM => betting_reveal_source,
                ROUND_CHECK_PROGRAM => round_check_source,
                ROUND_CALL_PROGRAM => round_call_source,
                ROUND_FOLD_PROGRAM => round_fold_source,
                SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM => settlement_timeout_continue_source,
                SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM => settlement_timeout_terminal_source,
                SETTLEMENT_NEXT_HAND_PROGRAM => settlement_next_hand_source,
                SETTLEMENT_SHOWDOWN_READY_PROGRAM => settlement_showdown_ready_source,
                SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM => settlement_showdown_ready_rit_source,
                SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM => settlement_showdown_terminal_source,
                SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM => settlement_showdown_terminal_rit_source,
                other => panic!("unknown verifier program {other}"),
            };
            assert_eq!(
                spec.public_input_count,
                spec.relation.parent_public_input_count()
            );
            assert_eq!(
                spec.overlay.map(|overlay| overlay.public_input_count),
                spec.relation.overlay_public_input_count()
            );
            assert_eq!(spec.effect_kind, spec.relation.effect_kind());
            assert_eq!(spec.authority_policy, spec.relation.authority_policy());
            assert_eq!(spec.finality_policy, spec.relation.finality_policy());
            assert_eq!(
                spec.actor_statement_index,
                spec.relation.actor_statement_index()
            );
            let expected_kinds = spec
                .relation
                .execution_argument_kinds()
                .iter()
                .map(|kind| match kind {
                    AleoExecutionArgumentKind::ParentStatement => LeoArgumentKind::ParentStatement,
                    AleoExecutionArgumentKind::ParentProof => LeoArgumentKind::ParentProof,
                    AleoExecutionArgumentKind::OverlayStatement => {
                        LeoArgumentKind::OverlayStatement
                    }
                    AleoExecutionArgumentKind::OverlayProof => LeoArgumentKind::OverlayProof,
                    AleoExecutionArgumentKind::ActorAddress => LeoArgumentKind::ActorAddress,
                    AleoExecutionArgumentKind::ActorSignature => LeoArgumentKind::ActorSignature,
                })
                .collect::<Vec<_>>();
            assert_eq!(spec.leo_argument_kinds, expected_kinds);
            let function_body = verifier_source
                .split_once(&format!("function {}:", spec.leo_function))
                .map(|(_, tail)| tail)
                .and_then(|tail| tail.split_once("finalize ").map(|(body, _)| body))
                .unwrap_or_else(|| {
                    panic!(
                        "compiled Leo function body is missing for {:?} ({})",
                        spec.relation, spec.leo_function
                    )
                });
            let expected_inputs = spec.leo_argument_kinds.len();
            assert_eq!(
                function_body
                    .lines()
                    .filter(|line| line.trim_start().starts_with("input "))
                    .count(),
                expected_inputs,
                "Leo execution argument count drift for {:?}",
                spec.relation
            );
            for (index, kind) in spec.leo_argument_kinds.iter().enumerate() {
                let fragment = match kind {
                    LeoArgumentKind::ParentStatement => format!(
                        "input r{index} as [field; {}u32].private;",
                        spec.public_input_count + 1
                    ),
                    LeoArgumentKind::ParentProof | LeoArgumentKind::OverlayProof => {
                        format!("input r{index} as [u8; 957u32].private;")
                    }
                    LeoArgumentKind::OverlayStatement => format!(
                        "input r{index} as [field; {}u32].private;",
                        spec.overlay
                            .expect("overlay statement spec")
                            .public_input_count
                            + 1
                    ),
                    LeoArgumentKind::ActorAddress => {
                        format!("input r{index} as address.private;")
                    }
                    LeoArgumentKind::ActorSignature => {
                        format!("input r{index} as signature.private;")
                    }
                };
                assert!(
                    function_body.contains(&fragment),
                    "Leo execution argument drift for {:?}: {fragment}",
                    spec.relation
                );
            }
            assert!(
                verifier_source.contains(&format!("function {}:", spec.leo_function)),
                "missing Leo function for {:?}",
                spec.relation
            );
            assert!(
                verifier_source.contains(&format!("mapping {}:", spec.vk_mapping)),
                "missing Leo VK mapping for {:?}",
                spec.relation
            );
            assert!(
                verifier_source.contains(&(spec.circuit_id)().to_string()),
                "Leo verifier circuit ID drift for {:?}",
                spec.relation
            );
            assert!(
                verifier_source.contains(&format!(
                    "snark.verify r{} {}u8",
                    verifier_register(spec.relation),
                    spec.public_input_count + 1
                )),
                "Leo public input ABI drift for {:?}",
                spec.relation
            );
            assert!(
                state_source.contains(&format!(
                    "assert.eq r{}.effect_kind {}u8;",
                    state_binding_register(spec.relation),
                    spec.effect_kind as u8
                )),
                "Leo effect kind drift for {:?}",
                spec.relation
            );
            if matches!(
                spec.relation,
                RelationKind::BettingTimeoutContinue | RelationKind::BettingTimeoutTerminal
            ) {
                assert!(
                    state_source.contains(&format!(
                        "assert.eq r{}.authority_kind 3u8;",
                        state_binding_register(spec.relation)
                    )),
                    "Leo permissionless authority drift for {:?}",
                    spec.relation
                );
            }
            if matches!(
                spec.relation,
                RelationKind::ShowdownTerminal | RelationKind::ShowdownTerminalRit
            ) {
                assert!(verifier_source.contains(
                    "cast r0[2u32] r0[3u32] r0[4u32] r2 r3 r4 r0[8u32] r0[9u32] r0[10u32] r0[11u32] r0[12u32] r0[13u32] 0field r0[22u32] r0[23u32] r0[27u32] r5 r0[28u32] into r8 as zgame_poker_state_v1.aleo/terminal_head_effect_v1;"
                ));
                assert!(state_source.contains("assert.eq r5.authority_kind 3u8;"));
                assert!(state_source.contains("assert.eq r0.authority 0field;"));
                assert!(
                    state_source
                        .contains("async commit_showdown_terminal_v1 r0 r1 self.caller into r2;")
                );
            }
            if let Some(overlay) = spec.overlay {
                assert!(verifier_source.contains(&format!("mapping {}:", overlay.vk_mapping)));
                assert!(verifier_source.contains(&(overlay.circuit_id)().to_string()));
            }
        }
    }

    #[test]
    fn manifest_and_key_artifacts_are_authenticated_without_key_generation() {
        let root = temp_root("authenticated");
        let keys = root.join("keys");
        write_test_keys(&keys);
        let manifest = AleoDeploymentManifest::from_key_directory(&keys).unwrap();
        let bytes = manifest.encode().unwrap();
        let artifact_digest = manifest.artifact_digest().unwrap();
        let manifest_path = root.join("deployment.borsh");
        fs::write(&manifest_path, bytes).unwrap();

        let registry =
            AuthenticatedDeploymentRegistry::load(&manifest_path, &keys, artifact_digest).unwrap();
        assert_eq!(registry.artifact_digest(), artifact_digest);
        let check = registry.relation(RelationKind::CheckContinue).unwrap();
        assert_eq!(
            check.parent.public_input_count,
            CHECK_CONTINUE_PUBLIC_INPUT_COUNT as u16
        );
        assert_eq!(
            check.parent.circuit_id,
            field_digest(check_continue_circuit_id()).unwrap()
        );
        assert_ne!(check.parent.manifest_digest, [0; 32]);
        assert!(
            !registry
                .load_proving_key(RelationKind::CheckContinue)
                .unwrap()
                .bytes
                .is_empty()
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn product_manifest_excludes_unhosted_timeout_relations() {
        let root = temp_root("product-subset");
        let keys = root.join("keys");
        write_test_keys(&keys);
        let manifest = AleoDeploymentManifest::from_product_key_directory(&keys).unwrap();
        assert_eq!(manifest.relations.len(), PRODUCT_RELATIONS.len());
        assert!(manifest.relations.iter().all(|entry| {
            PRODUCT_RELATIONS.contains(&entry.relation)
                && !matches!(
                    entry.relation,
                    RelationKind::BettingTimeoutContinue | RelationKind::BettingTimeoutTerminal
                )
        }));
        assert_eq!(
            AleoDeploymentManifest::decode(&manifest.encode().unwrap()).unwrap(),
            manifest
        );
    }

    #[test]
    fn tampered_or_missing_key_never_authenticates() {
        let root = temp_root("tampered");
        let keys = root.join("keys");
        write_test_keys(&keys);
        let manifest = AleoDeploymentManifest::from_key_directory(&keys).unwrap();
        let bytes = manifest.encode().unwrap();
        let artifact_digest = manifest.artifact_digest().unwrap();
        let manifest_path = root.join("deployment.borsh");
        fs::write(&manifest_path, bytes).unwrap();

        fs::write(keys.join("check_continue_v1.vk"), b"tampered key").unwrap();
        assert!(
            AuthenticatedDeploymentRegistry::load(&manifest_path, &keys, artifact_digest).is_err()
        );
        fs::remove_file(keys.join("check_continue_v1.vk")).unwrap();
        assert!(
            AuthenticatedDeploymentRegistry::load(&manifest_path, &keys, artifact_digest).is_err()
        );

        let _ = fs::remove_dir_all(root);
    }

    fn verifier_register(relation: RelationKind) -> u8 {
        match relation {
            RelationKind::CheckContinue
            | RelationKind::CallContinue
            | RelationKind::FoldContinue => 10,
            RelationKind::BetContinue | RelationKind::RaiseContinue => 11,
            RelationKind::CheckRoundAdvance => 15,
            RelationKind::CallRoundAdvance => 14,
            RelationKind::BettingTimeoutContinue => 6,
            RelationKind::BettingTimeoutTerminal => 8,
            RelationKind::NextHand => 10,
            RelationKind::FoldUncontestedTerminal => 13,
            RelationKind::RevealComplete => 6,
            RelationKind::ShowdownTerminal
            | RelationKind::ShowdownTerminalRit
            | RelationKind::ShowdownReady
            | RelationKind::ShowdownReadyRit => 9,
        }
    }

    fn state_binding_register(relation: RelationKind) -> u8 {
        match relation {
            RelationKind::BettingTimeoutContinue => 4,
            RelationKind::BettingTimeoutTerminal | RelationKind::NextHand => 5,
            RelationKind::CheckContinue
            | RelationKind::CallContinue
            | RelationKind::RaiseContinue
            | RelationKind::BetContinue
            | RelationKind::FoldContinue => 4,
            RelationKind::CheckRoundAdvance | RelationKind::CallRoundAdvance => 5,
            RelationKind::FoldUncontestedTerminal
            | RelationKind::ShowdownTerminal
            | RelationKind::ShowdownTerminalRit
            | RelationKind::ShowdownReady
            | RelationKind::ShowdownReadyRit => 5,
            RelationKind::RevealComplete => 4,
        }
    }
}
