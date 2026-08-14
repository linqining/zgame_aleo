//! Aleo-native authoritative poker state.
//!
//! The product runtime owns these exact circuit openings. There is no
//! `TexasPokerTable`, zchain receipt, Stwo state, or compatibility projection
//! between gameplay and proving.

use aleo_coordinator::RelationKind;
use aleo_finality::{Digest, LogicalHead};
use aleo_varuna::{
    AsyncTransition, BetContinuePublicInputs, BetContinueWitness, BettingGlobal, BettingLifecycle,
    BettingRules, CallContinuePublicInputs, CallContinueWitness,
    CallRoundAdvanceOverlayPublicInputs, CallRoundAdvancePublicInputs, CallRoundAdvanceWitness,
    CheckContinuePublicInputs, CheckContinueWitness, CheckRoundAdvancePublicInputs, DECK_SIZE,
    FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT, FeeConfig, FoldContinuePublicInputs,
    FoldContinueWitness, FoldUncontestedTerminalPublicInputs, FoldUncontestedTerminalWitness,
    IncrementalContinueWitness, MAX_SEATS, NEXT_HAND_PUBLIC_INPUT_COUNT, NativeField,
    NextHandPublicInputs, NextHandTransition, NextHandWitness, REVEAL_COMPLETE_PUBLIC_INPUT_COUNT,
    RaiseContinuePublicInputs, RaiseContinueWitness, RevealCompletePublicInputs,
    RevealCompleteWitness, RevealLifecycle, RoundAdvanceOverlayPublicInputs, RoundAdvanceWitness,
    RoundOverlayState, SHOWDOWN_READY_PUBLIC_INPUT_COUNT, SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT,
    SeatOpening, ShowdownReadyOpening, ShowdownReadyPublicInputs, ShowdownReadyWitness,
    ShowdownTerminalPublicInputs, ShowdownTerminalWitness, TerminalLifecycle,
    apply_bet_continue_native, apply_call_continue_native, apply_check_continue_native,
    apply_fold_continue_native, apply_raise_continue_native, bet_continue_circuit_id,
    build_state_path_native, call_continue_circuit_id, check_continue_circuit_id,
    complete_fold_uncontested_terminal_witness, complete_next_hand_witness,
    complete_reveal_complete_witness, complete_showdown_ready_rit_witness,
    complete_showdown_ready_witness, complete_showdown_terminal_rit_witness,
    complete_showdown_terminal_witness, derive_bet_continue_public_inputs,
    derive_call_continue_public_inputs, derive_call_round_advance_overlay_public_inputs,
    derive_call_round_advance_public_inputs, derive_check_continue_public_inputs,
    derive_check_round_advance_public_inputs, derive_fold_continue_public_inputs,
    derive_fold_uncontested_terminal_public_inputs, derive_next_hand_public_inputs,
    derive_raise_continue_public_inputs, derive_reveal_complete_public_inputs,
    derive_round_advance_overlay_public_inputs, derive_showdown_terminal_public_inputs,
    derive_showdown_terminal_rit_public_inputs, fold_continue_circuit_id,
    fold_uncontested_terminal_circuit_id, hash_fee_config_native,
    incremental_state::{
        StatePath, compose_state_root_native, compute_full_seat_root_native,
        hash_bet_vector_native, hash_global_native, hash_lifecycle_native,
        hash_reveal_global_native, hash_reveal_lifecycle_native, hash_rules_native,
        hash_terminal_global_native, hash_terminal_lifecycle_native,
    },
    prepare_call_round_advance_native, prepare_check_round_advance_native,
    raise_continue_circuit_id, validate_bet_continue_native, validate_call_continue_native,
    validate_call_round_advance_link, validate_call_round_advance_native,
    validate_call_round_advance_overlay_native, validate_check_continue_native,
    validate_check_round_advance_native, validate_fold_continue_native,
    validate_fold_uncontested_terminal_native, validate_next_hand_native,
    validate_raise_continue_native, validate_reveal_complete_native, validate_round_advance_link,
    validate_round_advance_overlay_native, validate_showdown_ready_native,
    validate_showdown_ready_rit_native, validate_showdown_terminal_native,
    validate_showdown_terminal_rit_native,
};
use std::io::{Cursor, Read};

use snarkvm_console::prelude::{FromBytes, ToBytes};
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GameError {
    #[error("invalid Aleo-native game state: {0}")]
    Invalid(String),
    #[error("unsupported Aleo-native transition: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, GameError>;

fn invalid(error: impl Into<String>) -> GameError {
    GameError::Invalid(error.into())
}

fn empty_seat_opening() -> SeatOpening {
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

fn field_digest(field: NativeField) -> Result<Digest> {
    field
        .to_bytes_le()
        .map_err(|error| invalid(format!("encode field: {error}")))?
        .try_into()
        .map_err(|_| invalid("field encoding is not 32 bytes"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BettingAction {
    Check,
    Call,
    Raise { target_total_bet: u64 },
    Bet { amount: u64 },
    Fold,
}

impl BettingAction {
    pub const fn relation(self) -> RelationKind {
        match self {
            Self::Check => RelationKind::CheckContinue,
            Self::Call => RelationKind::CallContinue,
            Self::Raise { .. } => RelationKind::RaiseContinue,
            Self::Bet { .. } => RelationKind::BetContinue,
            Self::Fold => RelationKind::FoldContinue,
        }
    }

    fn circuit_id(self) -> NativeField {
        match self {
            Self::Check => check_continue_circuit_id(),
            Self::Call => call_continue_circuit_id(),
            Self::Raise { .. } => raise_continue_circuit_id(),
            Self::Bet { .. } => bet_continue_circuit_id(),
            Self::Fold => fold_continue_circuit_id(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BettingTableState {
    pub rules: BettingRules,
    pub global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub bets: [u64; MAX_SEATS],
    pub lifecycle: BettingLifecycle,
    pub fee_config: FeeConfig,
    pub overlay: RoundOverlayState,
    /// Commitment of the relation that produced this state. The initial table
    /// head receives this value from the confirmed Aleo `table_head` mapping.
    pub transition_commitment: NativeField,
}

impl BettingTableState {
    pub fn validate(&self) -> Result<()> {
        self.rules
            .validate()
            .map_err(|error| invalid(format!("rules: {error}")))?;
        self.global
            .validate()
            .map_err(|error| invalid(format!("global: {error}")))?;
        self.lifecycle
            .validate(self.global.seat_capacity)
            .map_err(|error| invalid(format!("lifecycle: {error}")))?;
        self.fee_config
            .validate()
            .map_err(|error| invalid(format!("fee config: {error}")))?;
        if self.rules.table_id != self.global.table_id
            || self.rules.max_players != self.global.seat_capacity
            || hash_rules_native(&self.rules)
                .map_err(|error| invalid(format!("hash rules: {error}")))?
                != self.global.rules_root
            || self.lifecycle.table_id != self.global.table_id
            || self.lifecycle.hand_id != self.global.hand_id
            || self.lifecycle.call_seq != self.global.call_seq
            || self.lifecycle.street != self.global.street
            || self.lifecycle.current_turn != self.global.current_turn
            || self.lifecycle.deadline_subject != self.global.current_turn
            || self.lifecycle.timeout_blocks != self.rules.betting_timeout_blocks
            || self.transition_commitment == NativeField::from_u64(0)
        {
            return Err(invalid(
                "rules, global, lifecycle, or head identity is spliced",
            ));
        }
        for index in 0..MAX_SEATS {
            if self.bets[index] != self.seats[index].bet {
                return Err(invalid(format!(
                    "seat {index} opening differs from the committed bet vector"
                )));
            }
        }
        self.overlay
            .validate(self.global.seat_capacity)
            .map_err(|error| invalid(format!("round overlay: {error}")))?;
        if self.overlay.table_id != self.global.table_id
            || self.overlay.hand_id != self.global.hand_id
            || self.overlay.participant_mask != self.global.deck_contributor_mask
        {
            return Err(invalid(
                "round overlay identity differs from the betting state",
            ));
        }
        self.state_root()?;
        Ok(())
    }

    pub fn state_root(&self) -> Result<NativeField> {
        let seats_root = compute_full_seat_root_native(&self.seats, self.global.seat_capacity)
            .map_err(|error| invalid(format!("seat root: {error}")))?;
        compose_state_root_native(
            hash_global_native(&self.global)
                .map_err(|error| invalid(format!("global root: {error}")))?,
            seats_root,
            hash_bet_vector_native(self.global.seat_capacity, &self.bets)
                .map_err(|error| invalid(format!("bet root: {error}")))?,
        )
        .map_err(|error| invalid(format!("state root: {error}")))
    }

    pub fn lifecycle_root(&self) -> Result<NativeField> {
        hash_lifecycle_native(&self.lifecycle, self.global.seat_capacity)
            .map_err(|error| invalid(format!("lifecycle root: {error}")))
    }

    pub fn overlay_root(&self) -> Result<NativeField> {
        self.overlay
            .digest(self.global.seat_capacity)
            .map_err(|error| invalid(format!("round overlay root: {error}")))
    }

    pub fn logical_head(&self) -> Result<LogicalHead> {
        self.validate()?;
        Ok(LogicalHead {
            table_id: field_digest(self.global.table_id)?,
            hand_id: self.global.hand_id,
            call_seq: self.global.call_seq,
            state_root: field_digest(self.state_root()?)?,
            lifecycle_root: field_digest(self.lifecycle_root()?)?,
            overlay_root: field_digest(self.overlay_root()?)?,
            transition_commitment: field_digest(self.transition_commitment)?,
        })
    }

    /// Durable codec for the exact Aleo-native tentative state. It contains
    /// only circuit-native openings and fixed-width scalars; no host game
    /// snapshot is embedded.
    pub fn encode_state_v1(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut writer = CodecWriter::new(b"AGSTATE1");
        writer.rules(&self.rules)?;
        writer.global(&self.global)?;
        for seat in &self.seats {
            writer.seat(seat)?;
        }
        for bet in self.bets {
            writer.u64(bet);
        }
        writer.lifecycle(&self.lifecycle)?;
        writer.u16(self.fee_config.rake_bps);
        writer.u64(self.fee_config.rake_cap);
        writer.u16(self.fee_config.operator_share_bps);
        writer.field(self.fee_config.operator_recipient)?;
        writer.field(self.fee_config.protocol_recipient)?;
        writer.round_overlay(&self.overlay)?;
        writer.field(self.transition_commitment)?;
        Ok(writer.finish())
    }

    pub fn decode_state_v1(bytes: &[u8]) -> Result<Self> {
        let mut reader = CodecReader::new(bytes, b"AGSTATE1")?;
        let rules = reader.rules()?;
        let global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let mut bets = [0u64; MAX_SEATS];
        for bet in &mut bets {
            *bet = reader.u64()?;
        }
        let lifecycle = reader.lifecycle()?;
        let fee_config = reader.fee_config()?;
        let overlay = reader.round_overlay()?;
        let transition_commitment = reader.field()?;
        reader.finish()?;
        let state = Self {
            rules,
            global,
            seats,
            bets,
            lifecycle,
            fee_config,
            overlay,
            transition_commitment,
        };
        state.validate()?;
        Ok(state)
    }

    fn continue_opening(&self) -> Result<IncrementalContinueWitness> {
        self.validate()?;
        let actor = self.global.current_turn;
        Ok(IncrementalContinueWitness {
            pre_global: self.global,
            actor_pre: self.seats[usize::from(actor)],
            actor_path: build_state_path_native(&self.seats, self.global.seat_capacity, actor)
                .map_err(|error| invalid(format!("actor path: {error}")))?,
            seat_bets: self.bets,
            pre_lifecycle: self.lifecycle,
            rules: self.rules,
        })
    }

    /// Prepare one same-street action directly from the Aleo-native state.
    /// The returned state is the exact post-opening used by the relation; a
    /// product service can persist it as the coordinator tentative artifact.
    pub fn prepare_continue(
        &self,
        action: BettingAction,
        manifest_digest: NativeField,
    ) -> Result<PreparedContinue> {
        if manifest_digest == NativeField::from_u64(0) {
            return Err(invalid("deployment manifest digest is zero"));
        }
        let opening = self.continue_opening()?;
        let actor = usize::from(self.global.current_turn);
        let (post_global, actor_post, post_lifecycle) = match action {
            BettingAction::Check => {
                let (global, lifecycle) = apply_check_continue_native(&opening)
                    .map_err(|error| transition_error(action, error))?;
                (global, opening.actor_pre, lifecycle)
            }
            BettingAction::Call => {
                let (_, global, seat, lifecycle) = apply_call_continue_native(&opening)
                    .map_err(|error| transition_error(action, error))?;
                (global, seat, lifecycle)
            }
            BettingAction::Raise { target_total_bet } => {
                let (_, global, seat, lifecycle) =
                    apply_raise_continue_native(&opening, target_total_bet)
                        .map_err(|error| transition_error(action, error))?;
                (global, seat, lifecycle)
            }
            BettingAction::Bet { amount } => {
                let (global, seat, lifecycle) = apply_bet_continue_native(&opening, amount)
                    .map_err(|error| transition_error(action, error))?;
                (global, seat, lifecycle)
            }
            BettingAction::Fold => {
                let (global, seat, lifecycle) = apply_fold_continue_native(&opening)
                    .map_err(|error| transition_error(action, error))?;
                (global, seat, lifecycle)
            }
        };
        let mut post = self.clone();
        post.global = post_global;
        post.seats[actor] = actor_post;
        post.bets[actor] = actor_post.bet;
        post.lifecycle = post_lifecycle;
        let async_transition = AsyncTransition {
            table_id: self.global.table_id,
            hand_id: self.global.hand_id,
            pre_call_seq: self.global.call_seq,
            post_call_seq: post.global.call_seq,
            pre_state_root: self.state_root()?,
            post_state_root: post.state_root()?,
            pre_lifecycle_root: self.lifecycle_root()?,
            post_lifecycle_root: post.lifecycle_root()?,
            pre_overlay_root: self.overlay_root()?,
            post_overlay_root: post.overlay_root()?,
            timeout_blocks: self.rules.betting_timeout_blocks,
            circuit_id: action.circuit_id(),
            manifest_digest,
        };
        let fee_config_hash = hash_fee_config_native(&self.fee_config)
            .map_err(|error| invalid(format!("fee config hash: {error}")))?;
        let (public, witness, transition_commitment) = match action {
            BettingAction::Check => {
                let witness = CheckContinueWitness {
                    transition: opening,
                    async_transition,
                };
                let public =
                    derive_check_continue_public_inputs(&witness, manifest_digest, fee_config_hash)
                        .map_err(|error| invalid(format!("check statement: {error}")))?;
                validate_check_continue_native(&public, &witness)
                    .map_err(|error| invalid(format!("check witness: {error}")))?;
                let commitment = public.transition_commitment;
                (
                    ContinuePublic::Check(public),
                    ContinueWitness::Check(witness),
                    commitment,
                )
            }
            BettingAction::Call => {
                let witness = CallContinueWitness {
                    transition: opening,
                    async_transition,
                };
                let public =
                    derive_call_continue_public_inputs(&witness, manifest_digest, fee_config_hash)
                        .map_err(|error| invalid(format!("call statement: {error}")))?;
                validate_call_continue_native(&public, &witness)
                    .map_err(|error| invalid(format!("call witness: {error}")))?;
                let commitment = public.transition_commitment;
                (
                    ContinuePublic::Call(public),
                    ContinueWitness::Call(witness),
                    commitment,
                )
            }
            BettingAction::Raise { target_total_bet } => {
                let witness = RaiseContinueWitness {
                    transition: opening,
                    async_transition,
                    target_total_bet,
                };
                let public =
                    derive_raise_continue_public_inputs(&witness, manifest_digest, fee_config_hash)
                        .map_err(|error| invalid(format!("raise statement: {error}")))?;
                validate_raise_continue_native(&public, &witness)
                    .map_err(|error| invalid(format!("raise witness: {error}")))?;
                let commitment = public.transition_commitment;
                (
                    ContinuePublic::Raise(public),
                    ContinueWitness::Raise(witness),
                    commitment,
                )
            }
            BettingAction::Bet { amount } => {
                let witness = BetContinueWitness {
                    transition: opening,
                    async_transition,
                    amount,
                };
                let public =
                    derive_bet_continue_public_inputs(&witness, manifest_digest, fee_config_hash)
                        .map_err(|error| invalid(format!("bet statement: {error}")))?;
                validate_bet_continue_native(&public, &witness)
                    .map_err(|error| invalid(format!("bet witness: {error}")))?;
                let commitment = public.transition_commitment;
                (
                    ContinuePublic::Bet(public),
                    ContinueWitness::Bet(witness),
                    commitment,
                )
            }
            BettingAction::Fold => {
                let witness = FoldContinueWitness {
                    transition: opening,
                    async_transition,
                };
                let public =
                    derive_fold_continue_public_inputs(&witness, manifest_digest, fee_config_hash)
                        .map_err(|error| invalid(format!("fold statement: {error}")))?;
                validate_fold_continue_native(&public, &witness)
                    .map_err(|error| invalid(format!("fold witness: {error}")))?;
                let commitment = public.transition_commitment;
                (
                    ContinuePublic::Fold(public),
                    ContinueWitness::Fold(witness),
                    commitment,
                )
            }
        };
        post.transition_commitment = transition_commitment;
        post.validate()?;
        Ok(PreparedContinue {
            relation: action.relation(),
            pre_head: self.logical_head()?,
            post_head: post.logical_head()?,
            post_state: post,
            public,
            witness,
        })
    }

    pub fn prepare_check_round_advance(
        &self,
        manifest_digest: NativeField,
    ) -> Result<PreparedCheckRoundAdvance> {
        self.validate()?;
        let (witness, transition) = prepare_check_round_advance_native(
            self.global,
            self.seats,
            self.lifecycle,
            self.rules,
            self.overlay,
            manifest_digest,
        )
        .map_err(|error| invalid(format!("check round witness: {error}")))?;
        let fee_config_hash = hash_fee_config_native(&self.fee_config)
            .map_err(|error| invalid(format!("fee config hash: {error}")))?;
        let public =
            derive_check_round_advance_public_inputs(&witness, manifest_digest, fee_config_hash)
                .map_err(|error| invalid(format!("check round statement: {error}")))?;
        let overlay_public = derive_round_advance_overlay_public_inputs(&witness)
            .map_err(|error| invalid(format!("check round overlay statement: {error}")))?;
        validate_check_round_advance_native(&public, &witness)
            .map_err(|error| invalid(format!("check round witness: {error}")))?;
        validate_round_advance_overlay_native(&overlay_public, &witness)
            .map_err(|error| invalid(format!("check round overlay witness: {error}")))?;
        validate_round_advance_link(&public, &overlay_public)
            .map_err(|error| invalid(format!("check round relation link: {error}")))?;
        let post_state = RevealTableState {
            rules: self.rules,
            global: transition.post_global,
            seats: transition.post_seats,
            lifecycle: transition.post_lifecycle,
            fee_config: self.fee_config,
            overlay: transition.post_overlay,
            transition_commitment: public.transition_commitment,
        };
        post_state.validate()?;
        Ok(PreparedCheckRoundAdvance {
            relation: RelationKind::CheckRoundAdvance,
            pre_head: self.logical_head()?,
            post_head: post_state.logical_head()?,
            post_state,
            public,
            overlay_public,
            witness,
        })
    }

    pub fn prepare_call_round_advance(
        &self,
        manifest_digest: NativeField,
    ) -> Result<PreparedCallRoundAdvance> {
        self.validate()?;
        let (witness, transition) = prepare_call_round_advance_native(
            self.global,
            self.seats,
            self.lifecycle,
            self.rules,
            self.overlay,
            manifest_digest,
        )
        .map_err(|error| invalid(format!("call round witness: {error}")))?;
        let fee_config_hash = hash_fee_config_native(&self.fee_config)
            .map_err(|error| invalid(format!("fee config hash: {error}")))?;
        let public =
            derive_call_round_advance_public_inputs(&witness, manifest_digest, fee_config_hash)
                .map_err(|error| invalid(format!("call round statement: {error}")))?;
        let overlay_public = derive_call_round_advance_overlay_public_inputs(&witness)
            .map_err(|error| invalid(format!("call round overlay statement: {error}")))?;
        validate_call_round_advance_native(&public, &witness)
            .map_err(|error| invalid(format!("call round witness: {error}")))?;
        validate_call_round_advance_overlay_native(&overlay_public, &witness)
            .map_err(|error| invalid(format!("call round overlay witness: {error}")))?;
        validate_call_round_advance_link(&public, &overlay_public)
            .map_err(|error| invalid(format!("call round relation link: {error}")))?;
        let post_state = RevealTableState {
            rules: self.rules,
            global: transition.post_global,
            seats: transition.post_seats,
            lifecycle: transition.post_lifecycle,
            fee_config: self.fee_config,
            overlay: transition.post_overlay,
            transition_commitment: public.transition_commitment,
        };
        post_state.validate()?;
        Ok(PreparedCallRoundAdvance {
            relation: RelationKind::CallRoundAdvance,
            pre_head: self.logical_head()?,
            post_head: post_state.logical_head()?,
            post_state,
            public,
            overlay_public,
            witness,
        })
    }

    pub fn prepare_fold_uncontested_terminal(
        &self,
        manifest_digest: NativeField,
    ) -> Result<PreparedFoldUncontestedTerminal> {
        self.validate()?;
        if manifest_digest == NativeField::from_u64(0) {
            return Err(invalid("deployment manifest digest is zero"));
        }
        let pre_overlay_root = self.overlay_root()?;
        let placeholder = NativeField::from_u64(1);
        let mut witness = FoldUncontestedTerminalWitness {
            pre_global: self.global,
            seats: self.seats,
            pre_lifecycle: self.lifecycle,
            post_lifecycle: TerminalLifecycle {
                table_id: self.global.table_id,
                hand_id: self.global.hand_id,
                call_seq: self.global.call_seq.saturating_add(1),
                phase: 6,
                settlement_commitment: placeholder,
                custody_commitment: placeholder,
            },
            rules: self.rules,
            fee_config: self.fee_config,
            async_transition: AsyncTransition {
                table_id: self.global.table_id,
                hand_id: self.global.hand_id,
                pre_call_seq: self.global.call_seq,
                post_call_seq: self.global.call_seq.saturating_add(1),
                pre_state_root: self.state_root()?,
                post_state_root: placeholder,
                pre_lifecycle_root: self.lifecycle_root()?,
                post_lifecycle_root: placeholder,
                pre_overlay_root,
                post_overlay_root: placeholder,
                timeout_blocks: 1,
                circuit_id: fold_uncontested_terminal_circuit_id(),
                manifest_digest,
            },
        };
        let transition = complete_fold_uncontested_terminal_witness(&mut witness, manifest_digest)
            .map_err(|error| invalid(format!("fold terminal witness: {error}")))?;
        let public = derive_fold_uncontested_terminal_public_inputs(&witness, manifest_digest)
            .map_err(|error| invalid(format!("fold terminal statement: {error}")))?;
        validate_fold_uncontested_terminal_native(&public, &witness)
            .map_err(|error| invalid(format!("fold terminal witness: {error}")))?;
        let post_state = TerminalTableState {
            rules: self.rules,
            global: transition.post_global,
            seats: transition.post_seats,
            lifecycle: transition.post_lifecycle,
            fee_config: self.fee_config,
            overlay_root: transition.post_overlay_root,
            transition_commitment: public.transition_commitment,
        };
        post_state.validate()?;
        Ok(PreparedFoldUncontestedTerminal {
            relation: RelationKind::FoldUncontestedTerminal,
            pre_head: self.logical_head()?,
            post_head: post_state.logical_head()?,
            post_state,
            public,
            witness,
        })
    }

    /// Product dispatcher for betting actions. A closing Call is selected
    /// directly from the authoritative Aleo state and never projected through
    /// a host-game compatibility model.
    pub fn prepare_action(
        &self,
        action: BettingAction,
        manifest_digest: NativeField,
    ) -> Result<PreparedBettingAction> {
        match self.prepare_continue(action, manifest_digest) {
            Ok(prepared) => Ok(PreparedBettingAction::Continue(prepared)),
            Err(GameError::Unsupported(message)) if message.contains("round-advance relation") => {
                match action {
                    BettingAction::Check => self
                        .prepare_check_round_advance(manifest_digest)
                        .map(PreparedBettingAction::CheckRoundAdvance),
                    BettingAction::Call => self
                        .prepare_call_round_advance(manifest_digest)
                        .map(PreparedBettingAction::CallRoundAdvance),
                    _ => Err(GameError::Unsupported(format!(
                        "{action:?} closes the round but has no dedicated Aleo relation"
                    ))),
                }
            }
            Err(GameError::Unsupported(message))
                if matches!(action, BettingAction::Fold)
                    && message.contains("FoldUncontestedTerminal") =>
            {
                self.prepare_fold_uncontested_terminal(manifest_digest)
                    .map(PreparedBettingAction::FoldUncontestedTerminal)
            }
            Err(error) => Err(error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealTableState {
    pub rules: BettingRules,
    pub global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub lifecycle: RevealLifecycle,
    pub fee_config: FeeConfig,
    pub overlay: RoundOverlayState,
    pub transition_commitment: NativeField,
}

impl RevealTableState {
    pub fn state_root(&self) -> Result<NativeField> {
        compose_state_root_native(
            hash_reveal_global_native(&self.global)
                .map_err(|error| invalid(format!("reveal global root: {error}")))?,
            compute_full_seat_root_native(&self.seats, self.global.seat_capacity)
                .map_err(|error| invalid(format!("reveal seat root: {error}")))?,
            hash_bet_vector_native(self.global.seat_capacity, &[0; MAX_SEATS])
                .map_err(|error| invalid(format!("reveal bet root: {error}")))?,
        )
        .map_err(|error| invalid(format!("reveal state root: {error}")))
    }

    pub fn lifecycle_root(&self) -> Result<NativeField> {
        hash_reveal_lifecycle_native(&self.lifecycle)
            .map_err(|error| invalid(format!("reveal lifecycle root: {error}")))
    }

    pub fn overlay_root(&self) -> Result<NativeField> {
        self.overlay
            .digest(self.global.seat_capacity)
            .map_err(|error| invalid(format!("reveal overlay root: {error}")))
    }

    pub fn validate(&self) -> Result<()> {
        self.rules
            .validate()
            .map_err(|error| invalid(format!("rules: {error}")))?;
        self.lifecycle
            .validate()
            .map_err(|error| invalid(format!("reveal lifecycle: {error}")))?;
        self.overlay
            .validate(self.global.seat_capacity)
            .map_err(|error| invalid(format!("reveal overlay: {error}")))?;
        let state_root = self.state_root()?;
        let overlay_root = self.overlay_root()?;
        if self.rules.table_id != self.global.table_id
            || self.rules.max_players != self.global.seat_capacity
            || hash_rules_native(&self.rules)
                .map_err(|error| invalid(format!("hash rules: {error}")))?
                != self.global.rules_root
            || self.lifecycle.table_id != self.global.table_id
            || self.lifecycle.hand_id != self.global.hand_id
            || self.lifecycle.call_seq != self.global.call_seq
            || self.lifecycle.phase != self.global.street
            || self.lifecycle.action_index != self.overlay.action_index
            || self.lifecycle.timeout_blocks != self.rules.reveal_timeout_blocks
            || self.lifecycle.overlay_root != overlay_root
            || self.overlay.table_id != self.global.table_id
            || self.overlay.hand_id != self.global.hand_id
            || self.overlay.participant_mask != self.global.deck_contributor_mask
            || self.overlay.economic_state_root != state_root
            || self.transition_commitment == NativeField::from_u64(0)
        {
            return Err(invalid("reveal state identity or commitment is spliced"));
        }
        if self
            .seats
            .iter()
            .take(usize::from(self.global.seat_capacity))
            .any(|seat| seat.bet != 0)
        {
            return Err(invalid("reveal state contains an uncollected seat bet"));
        }
        Ok(())
    }

    pub fn logical_head(&self) -> Result<LogicalHead> {
        self.validate()?;
        Ok(LogicalHead {
            table_id: field_digest(self.global.table_id)?,
            hand_id: self.global.hand_id,
            call_seq: self.global.call_seq,
            state_root: field_digest(self.state_root()?)?,
            lifecycle_root: field_digest(self.lifecycle_root()?)?,
            overlay_root: field_digest(self.overlay_root()?)?,
            transition_commitment: field_digest(self.transition_commitment)?,
        })
    }

    pub fn encode_state_v1(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut writer = CodecWriter::new(b"AGRSTATE");
        writer.rules(&self.rules)?;
        writer.global(&self.global)?;
        for seat in &self.seats {
            writer.seat(seat)?;
        }
        writer.reveal_lifecycle(&self.lifecycle)?;
        writer.u16(self.fee_config.rake_bps);
        writer.u64(self.fee_config.rake_cap);
        writer.u16(self.fee_config.operator_share_bps);
        writer.field(self.fee_config.operator_recipient)?;
        writer.field(self.fee_config.protocol_recipient)?;
        writer.round_overlay(&self.overlay)?;
        writer.field(self.transition_commitment)?;
        Ok(writer.finish())
    }

    pub fn decode_state_v1(bytes: &[u8]) -> Result<Self> {
        let mut reader = CodecReader::new(bytes, b"AGRSTATE")?;
        let rules = reader.rules()?;
        let global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let lifecycle = reader.reveal_lifecycle()?;
        let fee_config = reader.fee_config()?;
        let overlay = reader.round_overlay()?;
        let transition_commitment = reader.field()?;
        reader.finish()?;
        let state = Self {
            rules,
            global,
            seats,
            lifecycle,
            fee_config,
            overlay,
            transition_commitment,
        };
        state.validate()?;
        Ok(state)
    }

    /// Complete a flop or turn reveal by opening the hand's Aleo-native deck
    /// commitment and return the exact next betting opening. The deck is
    /// private proving material; only the authenticated board root appears in
    /// the public relation statement.
    pub fn prepare_reveal_complete(
        &self,
        deck: [u8; DECK_SIZE],
        manifest_digest: NativeField,
    ) -> Result<PreparedRevealComplete> {
        self.validate()?;
        let mut witness = RevealCompleteWitness {
            pre_global: self.global,
            seats: self.seats,
            pre_lifecycle: self.lifecycle,
            rules: self.rules,
            pre_overlay: self.overlay,
            deck,
            async_transition: AsyncTransition {
                table_id: self.global.table_id,
                hand_id: self.global.hand_id,
                pre_call_seq: self.global.call_seq,
                post_call_seq: self.global.call_seq.saturating_add(1),
                pre_state_root: NativeField::from_u64(1),
                post_state_root: NativeField::from_u64(1),
                pre_lifecycle_root: NativeField::from_u64(1),
                post_lifecycle_root: NativeField::from_u64(1),
                pre_overlay_root: NativeField::from_u64(1),
                post_overlay_root: NativeField::from_u64(1),
                timeout_blocks: self.rules.betting_timeout_blocks,
                circuit_id: aleo_varuna::reveal_complete_circuit_id(),
                manifest_digest,
            },
        };
        let transition = complete_reveal_complete_witness(&mut witness, manifest_digest)
            .map_err(|error| invalid(format!("reveal complete witness: {error}")))?;
        let fee_config_hash = hash_fee_config_native(&self.fee_config)
            .map_err(|error| invalid(format!("fee config hash: {error}")))?;
        let public =
            derive_reveal_complete_public_inputs(&witness, manifest_digest, fee_config_hash)
                .map_err(|error| invalid(format!("reveal complete statement: {error}")))?;
        validate_reveal_complete_native(&public, &witness)
            .map_err(|error| invalid(format!("reveal complete witness: {error}")))?;
        let mut post_state = BettingTableState {
            rules: self.rules,
            global: transition.post_global,
            seats: self.seats,
            bets: [0; MAX_SEATS],
            lifecycle: transition.post_lifecycle,
            fee_config: self.fee_config,
            overlay: self.overlay,
            transition_commitment: public.transition_commitment,
        };
        post_state.transition_commitment = public.transition_commitment;
        post_state.validate()?;
        Ok(PreparedRevealComplete {
            relation: RelationKind::RevealComplete,
            pre_head: self.logical_head()?,
            post_head: post_state.logical_head()?,
            post_state,
            public,
            witness,
            board: transition.board,
        })
    }

    /// Open the committed river cards into the READY overlay that is consumed
    /// directly by the showdown terminal relation. The resulting state is an
    /// Aleo-native opening, not a projection into a host poker engine.
    pub fn prepare_showdown_ready(
        &self,
        deck: [u8; DECK_SIZE],
        manifest_digest: NativeField,
    ) -> Result<PreparedShowdownReady> {
        self.validate()?;
        let rit = self.global.runout_count == 2;
        let relation = if rit {
            RelationKind::ShowdownReadyRit
        } else {
            RelationKind::ShowdownReady
        };
        let circuit_id = if rit {
            aleo_varuna::showdown_ready_rit_circuit_id()
        } else {
            aleo_varuna::showdown_ready_circuit_id()
        };
        let mut witness = ShowdownReadyWitness {
            pre_global: self.global,
            seats: self.seats,
            pre_lifecycle: self.lifecycle,
            post_lifecycle: self.lifecycle,
            rules: self.rules,
            pre_overlay: self.overlay,
            deck,
            async_transition: AsyncTransition {
                table_id: self.global.table_id,
                hand_id: self.global.hand_id,
                pre_call_seq: self.global.call_seq,
                post_call_seq: self.global.call_seq.saturating_add(1),
                pre_state_root: NativeField::from_u64(1),
                post_state_root: NativeField::from_u64(1),
                pre_lifecycle_root: NativeField::from_u64(1),
                post_lifecycle_root: NativeField::from_u64(1),
                pre_overlay_root: NativeField::from_u64(1),
                post_overlay_root: NativeField::from_u64(1),
                timeout_blocks: self.rules.reveal_timeout_blocks,
                circuit_id,
                manifest_digest,
            },
        };
        let transition = if rit {
            complete_showdown_ready_rit_witness(&mut witness, manifest_digest)
        } else {
            complete_showdown_ready_witness(&mut witness, manifest_digest)
        }
        .map_err(|error| invalid(format!("showdown READY witness: {error}")))?;
        let fee_config_hash = hash_fee_config_native(&self.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?;
        let public = if rit {
            let public = aleo_varuna::derive_showdown_ready_rit_public_inputs(
                &witness,
                manifest_digest,
                fee_config_hash,
            )
            .map_err(|error| invalid(format!("RIT showdown READY statement: {error}")))?;
            validate_showdown_ready_rit_native(&public, &witness)
                .map_err(|error| invalid(format!("RIT showdown READY witness: {error}")))?;
            public
        } else {
            let public = aleo_varuna::derive_showdown_ready_public_inputs(
                &witness,
                manifest_digest,
                fee_config_hash,
            )
            .map_err(|error| invalid(format!("showdown READY statement: {error}")))?;
            validate_showdown_ready_native(&public, &witness)
                .map_err(|error| invalid(format!("showdown READY witness: {error}")))?;
            public
        };
        let post_state = ShowdownReadyTableState {
            rules: self.rules,
            global: transition.post_global,
            seats: self.seats,
            lifecycle: transition.post_lifecycle,
            fee_config: self.fee_config,
            ready: transition.ready,
            transition_commitment: public.transition_commitment,
        };
        post_state.validate()?;
        Ok(PreparedShowdownReady {
            relation,
            pre_head: self.logical_head()?,
            post_head: post_state.logical_head()?,
            post_state,
            public,
            witness,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowdownReadyTableState {
    pub rules: BettingRules,
    pub global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub lifecycle: RevealLifecycle,
    pub fee_config: FeeConfig,
    pub ready: ShowdownReadyOpening,
    pub transition_commitment: NativeField,
}

impl ShowdownReadyTableState {
    pub const fn is_rit(&self) -> bool {
        self.global.runout_count == 2
    }

    pub fn state_root(&self) -> Result<NativeField> {
        compose_state_root_native(
            hash_reveal_global_native(&self.global)
                .map_err(|error| invalid(format!("READY global root: {error}")))?,
            compute_full_seat_root_native(&self.seats, self.global.seat_capacity)
                .map_err(|error| invalid(format!("READY seat root: {error}")))?,
            hash_bet_vector_native(self.global.seat_capacity, &[0; MAX_SEATS])
                .map_err(|error| invalid(format!("READY bet root: {error}")))?,
        )
        .map_err(|error| invalid(format!("READY state root: {error}")))
    }

    pub fn lifecycle_root(&self) -> Result<NativeField> {
        hash_reveal_lifecycle_native(&self.lifecycle)
            .map_err(|error| invalid(format!("READY lifecycle root: {error}")))
    }

    pub fn overlay_root(&self) -> Result<NativeField> {
        if self.is_rit() {
            self.ready.rit_digest(self.global.seat_capacity)
        } else {
            self.ready.digest(self.global.seat_capacity)
        }
        .map_err(|error| invalid(format!("READY overlay root: {error}")))
    }

    pub fn validate(&self) -> Result<()> {
        self.rules
            .validate()
            .map_err(|error| invalid(format!("rules: {error}")))?;
        self.lifecycle
            .validate()
            .map_err(|error| invalid(format!("READY lifecycle: {error}")))?;
        self.fee_config
            .validate()
            .map_err(|error| invalid(format!("fee config: {error}")))?;
        if self.is_rit() {
            self.ready
                .validate_rit(self.global.seat_capacity)
                .map_err(|error| invalid(format!("RIT READY opening: {error}")))?;
        } else {
            self.ready
                .validate(self.global.seat_capacity)
                .map_err(|error| invalid(format!("READY opening: {error}")))?;
        }
        let state_root = self.state_root()?;
        let overlay_root = self.overlay_root()?;
        if self.rules.table_id != self.global.table_id
            || self.rules.max_players != self.global.seat_capacity
            || hash_rules_native(&self.rules)
                .map_err(|error| invalid(format!("hash rules: {error}")))?
                != self.global.rules_root
            || self.global.street != 5
            || self.global.reveal_phase != 5
            || self.lifecycle.table_id != self.global.table_id
            || self.lifecycle.hand_id != self.global.hand_id
            || self.lifecycle.call_seq != self.global.call_seq
            || self.lifecycle.phase != 5
            || self.lifecycle.action_index != self.ready.action_index
            || self.lifecycle.timeout_blocks != self.rules.reveal_timeout_blocks
            || self.lifecycle.overlay_root != overlay_root
            || self.ready.table_id != self.global.table_id
            || self.ready.hand_id != self.global.hand_id
            || self.ready.participant_mask != self.global.dealt_mask
            || self.ready.economic_state_root != state_root
            || self.transition_commitment == NativeField::from_u64(0)
        {
            return Err(invalid("READY state identity or commitment is spliced"));
        }
        if self
            .seats
            .iter()
            .take(usize::from(self.global.seat_capacity))
            .any(|seat| seat.bet != 0)
        {
            return Err(invalid("READY state contains an uncollected seat bet"));
        }
        Ok(())
    }

    pub fn logical_head(&self) -> Result<LogicalHead> {
        self.validate()?;
        Ok(LogicalHead {
            table_id: field_digest(self.global.table_id)?,
            hand_id: self.global.hand_id,
            call_seq: self.global.call_seq,
            state_root: field_digest(self.state_root()?)?,
            lifecycle_root: field_digest(self.lifecycle_root()?)?,
            overlay_root: field_digest(self.overlay_root()?)?,
            transition_commitment: field_digest(self.transition_commitment)?,
        })
    }

    pub fn prepare_showdown_terminal(
        &self,
        manifest_digest: NativeField,
    ) -> Result<PreparedShowdownTerminal> {
        self.validate()?;
        let rit = self.is_rit();
        let relation = if rit {
            RelationKind::ShowdownTerminalRit
        } else {
            RelationKind::ShowdownTerminal
        };
        let circuit_id = if rit {
            aleo_varuna::showdown_terminal_rit_circuit_id()
        } else {
            aleo_varuna::showdown_terminal_circuit_id()
        };
        let mut witness = ShowdownTerminalWitness {
            pre_global: self.global,
            seats: self.seats,
            pre_lifecycle: self.lifecycle,
            post_lifecycle: TerminalLifecycle {
                table_id: self.global.table_id,
                hand_id: self.global.hand_id,
                call_seq: self.global.call_seq.saturating_add(1),
                phase: 6,
                settlement_commitment: NativeField::from_u64(1),
                custody_commitment: NativeField::from_u64(1),
            },
            rules: self.rules,
            fee_config: self.fee_config,
            ready: self.ready.clone(),
            async_transition: AsyncTransition {
                table_id: self.global.table_id,
                hand_id: self.global.hand_id,
                pre_call_seq: self.global.call_seq,
                post_call_seq: self.global.call_seq.saturating_add(1),
                pre_state_root: NativeField::from_u64(1),
                post_state_root: NativeField::from_u64(1),
                pre_lifecycle_root: NativeField::from_u64(1),
                post_lifecycle_root: NativeField::from_u64(1),
                pre_overlay_root: NativeField::from_u64(1),
                post_overlay_root: NativeField::from_u64(1),
                timeout_blocks: 1,
                circuit_id,
                manifest_digest,
            },
        };
        let transition = if rit {
            complete_showdown_terminal_rit_witness(&mut witness, manifest_digest)
        } else {
            complete_showdown_terminal_witness(&mut witness, manifest_digest)
        }
        .map_err(|error| invalid(format!("showdown terminal witness: {error}")))?;
        let public = if rit {
            let public = derive_showdown_terminal_rit_public_inputs(&witness, manifest_digest)
                .map_err(|error| invalid(format!("RIT showdown statement: {error}")))?;
            validate_showdown_terminal_rit_native(&public, &witness)
                .map_err(|error| invalid(format!("RIT showdown witness: {error}")))?;
            public
        } else {
            let public = derive_showdown_terminal_public_inputs(&witness, manifest_digest)
                .map_err(|error| invalid(format!("showdown statement: {error}")))?;
            validate_showdown_terminal_native(&public, &witness)
                .map_err(|error| invalid(format!("showdown witness: {error}")))?;
            public
        };
        let post_state = TerminalTableState {
            rules: self.rules,
            global: transition.post_global,
            seats: transition.post_seats,
            lifecycle: transition.post_lifecycle,
            fee_config: self.fee_config,
            overlay_root: public.post_overlay_root,
            transition_commitment: public.transition_commitment,
        };
        post_state.validate()?;
        Ok(PreparedShowdownTerminal {
            relation,
            pre_head: self.logical_head()?,
            post_head: post_state.logical_head()?,
            post_state,
            public,
            witness,
        })
    }

    pub fn encode_state_v1(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut writer = CodecWriter::new(b"AGSRDYST");
        writer.rules(&self.rules)?;
        writer.global(&self.global)?;
        for seat in &self.seats {
            writer.seat(seat)?;
        }
        writer.reveal_lifecycle(&self.lifecycle)?;
        writer.u16(self.fee_config.rake_bps);
        writer.u64(self.fee_config.rake_cap);
        writer.u16(self.fee_config.operator_share_bps);
        writer.field(self.fee_config.operator_recipient)?;
        writer.field(self.fee_config.protocol_recipient)?;
        writer.showdown_ready(&self.ready)?;
        writer.field(self.transition_commitment)?;
        Ok(writer.finish())
    }

    pub fn decode_state_v1(bytes: &[u8]) -> Result<Self> {
        let mut reader = CodecReader::new(bytes, b"AGSRDYST")?;
        let rules = reader.rules()?;
        let global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let lifecycle = reader.reveal_lifecycle()?;
        let fee_config = reader.fee_config()?;
        let ready = reader.showdown_ready()?;
        let transition_commitment = reader.field()?;
        reader.finish()?;
        let state = Self {
            rules,
            global,
            seats,
            lifecycle,
            fee_config,
            ready,
            transition_commitment,
        };
        state.validate()?;
        Ok(state)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalTableState {
    pub rules: BettingRules,
    pub global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub lifecycle: TerminalLifecycle,
    pub fee_config: FeeConfig,
    pub overlay_root: NativeField,
    pub transition_commitment: NativeField,
}

impl TerminalTableState {
    pub fn state_root(&self) -> Result<NativeField> {
        compose_state_root_native(
            hash_terminal_global_native(&self.global)
                .map_err(|error| invalid(format!("terminal global root: {error}")))?,
            compute_full_seat_root_native(&self.seats, self.global.seat_capacity)
                .map_err(|error| invalid(format!("terminal seat root: {error}")))?,
            hash_bet_vector_native(self.global.seat_capacity, &[0; MAX_SEATS])
                .map_err(|error| invalid(format!("terminal bet root: {error}")))?,
        )
        .map_err(|error| invalid(format!("terminal state root: {error}")))
    }

    pub fn lifecycle_root(&self) -> Result<NativeField> {
        hash_terminal_lifecycle_native(&self.lifecycle)
            .map_err(|error| invalid(format!("terminal lifecycle root: {error}")))
    }

    pub fn validate(&self) -> Result<()> {
        self.rules
            .validate()
            .map_err(|error| invalid(format!("rules: {error}")))?;
        self.lifecycle
            .validate()
            .map_err(|error| invalid(format!("terminal lifecycle: {error}")))?;
        self.fee_config
            .validate()
            .map_err(|error| invalid(format!("fee config: {error}")))?;
        self.state_root()?;
        if self.rules.table_id != self.global.table_id
            || self.rules.max_players != self.global.seat_capacity
            || hash_rules_native(&self.rules)
                .map_err(|error| invalid(format!("hash rules: {error}")))?
                != self.global.rules_root
            || self.lifecycle.table_id != self.global.table_id
            || self.lifecycle.hand_id != self.global.hand_id
            || self.lifecycle.call_seq != self.global.call_seq
            || self.lifecycle.phase != 6
            || self.overlay_root == NativeField::from_u64(0)
            || self.transition_commitment == NativeField::from_u64(0)
        {
            return Err(invalid("terminal state identity or commitment is spliced"));
        }
        Ok(())
    }

    pub fn logical_head(&self) -> Result<LogicalHead> {
        self.validate()?;
        Ok(LogicalHead {
            table_id: field_digest(self.global.table_id)?,
            hand_id: self.global.hand_id,
            call_seq: self.global.call_seq,
            state_root: field_digest(self.state_root()?)?,
            lifecycle_root: field_digest(self.lifecycle_root()?)?,
            overlay_root: field_digest(self.overlay_root)?,
            transition_commitment: field_digest(self.transition_commitment)?,
        })
    }

    pub fn prepare_next_hand(
        &self,
        deck_lineage_root: NativeField,
        deck: [u8; DECK_SIZE],
        manifest_digest: NativeField,
    ) -> Result<PreparedNextHand> {
        self.validate()?;
        let participant_mask = self.global.occupied_mask;
        let post_hand_id = self
            .global
            .hand_id
            .checked_add(1)
            .ok_or_else(|| invalid("next-hand ID overflow"))?;
        let opening_root = aleo_varuna::deck_opening_root_native(
            self.global.table_id,
            post_hand_id,
            participant_mask,
            deck_lineage_root,
            &deck,
        )
        .map_err(|error| invalid(format!("next-hand deck opening: {error}")))?;
        let mut witness = NextHandWitness {
            pre_global: self.global,
            pre_seats: self.seats,
            pre_lifecycle: self.lifecycle,
            rules: self.rules,
            overlay_opening_root: opening_root,
            deck_lineage_root,
            deck,
            transition: NextHandTransition {
                table_id: self.global.table_id,
                pre_hand_id: self.global.hand_id,
                post_hand_id,
                pre_call_seq: self.global.call_seq,
                post_call_seq: 0,
                pre_state_root: NativeField::from_u64(1),
                post_state_root: NativeField::from_u64(1),
                pre_lifecycle_root: NativeField::from_u64(1),
                post_lifecycle_root: NativeField::from_u64(1),
                pre_overlay_root: NativeField::from_u64(1),
                post_overlay_root: NativeField::from_u64(1),
                timeout_blocks: self.rules.betting_timeout_blocks,
                circuit_id: aleo_varuna::next_hand_circuit_id(),
                manifest_digest,
            },
        };
        let transition = complete_next_hand_witness(&mut witness, manifest_digest)
            .map_err(|error| invalid(format!("next-hand witness: {error}")))?;
        let fee_config_hash = hash_fee_config_native(&self.fee_config)
            .map_err(|error| invalid(format!("hash fee config: {error}")))?;
        let public = derive_next_hand_public_inputs(&witness, manifest_digest, fee_config_hash)
            .map_err(|error| invalid(format!("next-hand statement: {error}")))?;
        validate_next_hand_native(&public, &witness)
            .map_err(|error| invalid(format!("next-hand witness: {error}")))?;
        let post_state = BettingTableState {
            rules: self.rules,
            global: transition.post_global,
            seats: transition.post_seats,
            bets: transition.post_seats.map(|seat| seat.bet),
            lifecycle: transition.post_lifecycle,
            fee_config: self.fee_config,
            overlay: transition.post_overlay,
            transition_commitment: public.transition_commitment,
        };
        post_state.validate()?;
        Ok(PreparedNextHand {
            relation: RelationKind::NextHand,
            pre_head: self.logical_head()?,
            post_head: post_state.logical_head()?,
            post_state,
            public,
            witness,
        })
    }

    pub fn encode_state_v1(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut writer = CodecWriter::new(b"AGTERM01");
        writer.rules(&self.rules)?;
        writer.global(&self.global)?;
        for seat in &self.seats {
            writer.seat(seat)?;
        }
        writer.terminal_lifecycle(&self.lifecycle)?;
        writer.u16(self.fee_config.rake_bps);
        writer.u64(self.fee_config.rake_cap);
        writer.u16(self.fee_config.operator_share_bps);
        writer.field(self.fee_config.operator_recipient)?;
        writer.field(self.fee_config.protocol_recipient)?;
        writer.field(self.overlay_root)?;
        writer.field(self.transition_commitment)?;
        Ok(writer.finish())
    }

    pub fn decode_state_v1(bytes: &[u8]) -> Result<Self> {
        let mut reader = CodecReader::new(bytes, b"AGTERM01")?;
        let rules = reader.rules()?;
        let global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let lifecycle = reader.terminal_lifecycle()?;
        let fee_config = reader.fee_config()?;
        let overlay_root = reader.field()?;
        let transition_commitment = reader.field()?;
        reader.finish()?;
        let state = Self {
            rules,
            global,
            seats,
            lifecycle,
            fee_config,
            overlay_root,
            transition_commitment,
        };
        state.validate()?;
        Ok(state)
    }
}

fn transition_error(action: BettingAction, error: String) -> GameError {
    if error.contains("no next actionable seat") {
        GameError::Unsupported(format!(
            "{action:?} closes the betting round; a dedicated round-advance relation is required"
        ))
    } else if error.contains("uncontested terminal") {
        GameError::Unsupported("fold closes the hand; use FoldUncontestedTerminal".into())
    } else {
        invalid(error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContinuePublic {
    Check(CheckContinuePublicInputs),
    Call(CallContinuePublicInputs),
    Raise(RaiseContinuePublicInputs),
    Bet(BetContinuePublicInputs),
    Fold(FoldContinuePublicInputs),
}

impl ContinuePublic {
    pub fn fields(&self) -> Vec<NativeField> {
        match self {
            Self::Check(value) => value.to_console_fields().to_vec(),
            Self::Call(value) => value.to_console_fields().to_vec(),
            Self::Raise(value) => value.to_console_fields().to_vec(),
            Self::Bet(value) => value.to_console_fields().to_vec(),
            Self::Fold(value) => value.to_console_fields().to_vec(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContinueWitness {
    Check(CheckContinueWitness),
    Call(CallContinueWitness),
    Raise(RaiseContinueWitness),
    Bet(BetContinueWitness),
    Fold(FoldContinueWitness),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedContinue {
    pub relation: RelationKind,
    pub pre_head: LogicalHead,
    pub post_head: LogicalHead,
    pub post_state: BettingTableState,
    pub public: ContinuePublic,
    pub witness: ContinueWitness,
}

impl PreparedContinue {
    /// Durable relation-witness codec consumed by the Aleo-native prover
    /// worker. This is the actual `aleo-varuna` opening, not a replayable host
    /// command or a second game-state implementation.
    pub fn encode_witness_v1(&self) -> Result<Vec<u8>> {
        let (transition, async_transition, action_value) = match &self.witness {
            ContinueWitness::Check(value) => (&value.transition, &value.async_transition, None),
            ContinueWitness::Call(value) => (&value.transition, &value.async_transition, None),
            ContinueWitness::Raise(value) => (
                &value.transition,
                &value.async_transition,
                Some(value.target_total_bet),
            ),
            ContinueWitness::Bet(value) => (
                &value.transition,
                &value.async_transition,
                Some(value.amount),
            ),
            ContinueWitness::Fold(value) => (&value.transition, &value.async_transition, None),
        };
        let mut writer = CodecWriter::new(b"AGWITN01");
        writer.u8(relation_tag(self.relation)?);
        writer.global(&transition.pre_global)?;
        writer.seat(&transition.actor_pre)?;
        writer.u8(transition.actor_path.leaf_index);
        for sibling in transition.actor_path.siblings {
            writer.field(sibling)?;
        }
        for bet in transition.seat_bets {
            writer.u64(bet);
        }
        writer.lifecycle(&transition.pre_lifecycle)?;
        writer.rules(&transition.rules)?;
        writer.async_transition(async_transition)?;
        match action_value {
            Some(value) => {
                writer.u8(1);
                writer.u64(value);
            }
            None => writer.u8(0),
        }
        Ok(writer.finish())
    }

    pub fn decode_witness_v1(bytes: &[u8]) -> Result<(RelationKind, ContinueWitness)> {
        let mut reader = CodecReader::new(bytes, b"AGWITN01")?;
        let relation = relation_from_tag(reader.u8()?)?;
        let pre_global = reader.global()?;
        let actor_pre = reader.seat()?;
        let leaf_index = reader.u8()?;
        let mut siblings = [NativeField::from_u64(0); 4];
        for sibling in &mut siblings {
            *sibling = reader.field()?;
        }
        let mut seat_bets = [0u64; MAX_SEATS];
        for bet in &mut seat_bets {
            *bet = reader.u64()?;
        }
        let pre_lifecycle = reader.lifecycle()?;
        let rules = reader.rules()?;
        let async_transition = reader.async_transition()?;
        let has_action_value = reader.u8()?;
        let action_value = match has_action_value {
            0 => None,
            1 => Some(reader.u64()?),
            _ => return Err(invalid("continue witness action-value flag is invalid")),
        };
        reader.finish()?;
        let transition = IncrementalContinueWitness {
            pre_global,
            actor_pre,
            actor_path: StatePath {
                leaf_index,
                siblings,
            },
            seat_bets,
            pre_lifecycle,
            rules,
        };
        let witness = match (relation, action_value) {
            (RelationKind::CheckContinue, None) => ContinueWitness::Check(CheckContinueWitness {
                transition,
                async_transition,
            }),
            (RelationKind::CallContinue, None) => ContinueWitness::Call(CallContinueWitness {
                transition,
                async_transition,
            }),
            (RelationKind::RaiseContinue, Some(target_total_bet)) => {
                ContinueWitness::Raise(RaiseContinueWitness {
                    transition,
                    async_transition,
                    target_total_bet,
                })
            }
            (RelationKind::BetContinue, Some(amount)) => ContinueWitness::Bet(BetContinueWitness {
                transition,
                async_transition,
                amount,
            }),
            (RelationKind::FoldContinue, None) => ContinueWitness::Fold(FoldContinueWitness {
                transition,
                async_transition,
            }),
            _ => {
                return Err(invalid(
                    "continue witness relation and action-value shape disagree",
                ));
            }
        };
        Ok((relation, witness))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedBettingAction {
    Continue(PreparedContinue),
    CheckRoundAdvance(PreparedCheckRoundAdvance),
    CallRoundAdvance(PreparedCallRoundAdvance),
    FoldUncontestedTerminal(PreparedFoldUncontestedTerminal),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedCheckRoundAdvance {
    pub relation: RelationKind,
    pub pre_head: LogicalHead,
    pub post_head: LogicalHead,
    pub post_state: RevealTableState,
    pub public: CheckRoundAdvancePublicInputs,
    pub overlay_public: RoundAdvanceOverlayPublicInputs,
    pub witness: RoundAdvanceWitness,
}

impl PreparedCheckRoundAdvance {
    pub fn parent_fields(&self) -> Vec<NativeField> {
        self.public.to_console_fields().to_vec()
    }

    pub fn overlay_fields(&self) -> Vec<NativeField> {
        self.overlay_public.to_console_fields().to_vec()
    }

    pub fn encode_witness_v1(&self) -> Result<Vec<u8>> {
        let mut writer = CodecWriter::new(b"AGHRND01");
        writer.global(&self.witness.pre_global)?;
        for seat in &self.witness.seats {
            writer.seat(seat)?;
        }
        writer.lifecycle(&self.witness.pre_lifecycle)?;
        writer.reveal_lifecycle(&self.witness.post_lifecycle)?;
        writer.rules(&self.witness.rules)?;
        writer.round_overlay(&self.witness.pre_overlay)?;
        writer.async_transition(&self.witness.async_transition)?;
        Ok(writer.finish())
    }

    pub fn decode_witness_v1(bytes: &[u8]) -> Result<RoundAdvanceWitness> {
        let mut reader = CodecReader::new(bytes, b"AGHRND01")?;
        let pre_global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let pre_lifecycle = reader.lifecycle()?;
        let post_lifecycle = reader.reveal_lifecycle()?;
        let rules = reader.rules()?;
        let pre_overlay = reader.round_overlay()?;
        let async_transition = reader.async_transition()?;
        reader.finish()?;
        Ok(RoundAdvanceWitness {
            pre_global,
            seats,
            pre_lifecycle,
            post_lifecycle,
            rules,
            pre_overlay,
            async_transition,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedCallRoundAdvance {
    pub relation: RelationKind,
    pub pre_head: LogicalHead,
    pub post_head: LogicalHead,
    pub post_state: RevealTableState,
    pub public: CallRoundAdvancePublicInputs,
    pub overlay_public: CallRoundAdvanceOverlayPublicInputs,
    pub witness: CallRoundAdvanceWitness,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedRevealComplete {
    pub relation: RelationKind,
    pub pre_head: LogicalHead,
    pub post_head: LogicalHead,
    pub post_state: BettingTableState,
    pub public: RevealCompletePublicInputs,
    pub witness: RevealCompleteWitness,
    pub board: [u8; 5],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedShowdownReady {
    pub relation: RelationKind,
    pub pre_head: LogicalHead,
    pub post_head: LogicalHead,
    pub post_state: ShowdownReadyTableState,
    pub public: ShowdownReadyPublicInputs,
    pub witness: ShowdownReadyWitness,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedShowdownTerminal {
    pub relation: RelationKind,
    pub pre_head: LogicalHead,
    pub post_head: LogicalHead,
    pub post_state: TerminalTableState,
    pub public: ShowdownTerminalPublicInputs,
    pub witness: ShowdownTerminalWitness,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedFoldUncontestedTerminal {
    pub relation: RelationKind,
    pub pre_head: LogicalHead,
    pub post_head: LogicalHead,
    pub post_state: TerminalTableState,
    pub public: FoldUncontestedTerminalPublicInputs,
    pub witness: FoldUncontestedTerminalWitness,
}

impl PreparedFoldUncontestedTerminal {
    pub fn fields(&self) -> [NativeField; FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT] {
        self.public.to_console_fields()
    }

    pub fn encode_witness_v1(&self) -> Result<Vec<u8>> {
        if self.relation != RelationKind::FoldUncontestedTerminal {
            return Err(invalid("fold terminal witness relation is invalid"));
        }
        let mut writer = CodecWriter::new(b"AGFTRM01");
        writer.global(&self.witness.pre_global)?;
        for seat in &self.witness.seats {
            writer.seat(seat)?;
        }
        writer.lifecycle(&self.witness.pre_lifecycle)?;
        writer.terminal_lifecycle(&self.witness.post_lifecycle)?;
        writer.rules(&self.witness.rules)?;
        writer.u16(self.witness.fee_config.rake_bps);
        writer.u64(self.witness.fee_config.rake_cap);
        writer.u16(self.witness.fee_config.operator_share_bps);
        writer.field(self.witness.fee_config.operator_recipient)?;
        writer.field(self.witness.fee_config.protocol_recipient)?;
        writer.async_transition(&self.witness.async_transition)?;
        Ok(writer.finish())
    }

    pub fn decode_witness_v1(bytes: &[u8]) -> Result<FoldUncontestedTerminalWitness> {
        let mut reader = CodecReader::new(bytes, b"AGFTRM01")?;
        let pre_global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let pre_lifecycle = reader.lifecycle()?;
        let post_lifecycle = reader.terminal_lifecycle()?;
        let rules = reader.rules()?;
        let fee_config = reader.fee_config()?;
        let async_transition = reader.async_transition()?;
        reader.finish()?;
        Ok(FoldUncontestedTerminalWitness {
            pre_global,
            seats,
            pre_lifecycle,
            post_lifecycle,
            rules,
            fee_config,
            async_transition,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedNextHand {
    pub relation: RelationKind,
    pub pre_head: LogicalHead,
    pub post_head: LogicalHead,
    pub post_state: BettingTableState,
    pub public: NextHandPublicInputs,
    pub witness: NextHandWitness,
}

impl PreparedNextHand {
    pub fn fields(&self) -> [NativeField; NEXT_HAND_PUBLIC_INPUT_COUNT] {
        self.public.to_console_fields()
    }

    pub fn encode_witness_v1(&self) -> Result<Vec<u8>> {
        if self.relation != RelationKind::NextHand {
            return Err(invalid("next-hand witness relation is invalid"));
        }
        let mut writer = CodecWriter::new(b"AGNXT001");
        writer.global(&self.witness.pre_global)?;
        for seat in &self.witness.pre_seats {
            writer.seat(seat)?;
        }
        writer.terminal_lifecycle(&self.witness.pre_lifecycle)?;
        writer.rules(&self.witness.rules)?;
        writer.field(self.witness.overlay_opening_root)?;
        writer.field(self.witness.deck_lineage_root)?;
        for card in self.witness.deck {
            writer.u8(card);
        }
        writer.next_hand_transition(&self.witness.transition)?;
        Ok(writer.finish())
    }

    pub fn decode_witness_v1(bytes: &[u8]) -> Result<NextHandWitness> {
        let mut reader = CodecReader::new(bytes, b"AGNXT001")?;
        let pre_global = reader.global()?;
        let mut pre_seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut pre_seats {
            *seat = reader.seat()?;
        }
        let pre_lifecycle = reader.terminal_lifecycle()?;
        let rules = reader.rules()?;
        let overlay_opening_root = reader.field()?;
        let deck_lineage_root = reader.field()?;
        let mut deck = [0u8; DECK_SIZE];
        for card in &mut deck {
            *card = reader.u8()?;
        }
        let transition = reader.next_hand_transition()?;
        reader.finish()?;
        Ok(NextHandWitness {
            pre_global,
            pre_seats,
            pre_lifecycle,
            rules,
            overlay_opening_root,
            deck_lineage_root,
            deck,
            transition,
        })
    }
}

impl PreparedShowdownTerminal {
    pub fn fields(&self) -> [NativeField; SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT] {
        self.public.to_console_fields()
    }

    pub fn encode_witness_v1(&self) -> Result<Vec<u8>> {
        if !matches!(
            self.relation,
            RelationKind::ShowdownTerminal | RelationKind::ShowdownTerminalRit
        ) {
            return Err(invalid("showdown terminal witness relation is invalid"));
        }
        let mut writer = CodecWriter::new(b"AGSDWN01");
        writer.u8(if self.relation == RelationKind::ShowdownTerminal {
            1
        } else {
            2
        });
        writer.global(&self.witness.pre_global)?;
        for seat in &self.witness.seats {
            writer.seat(seat)?;
        }
        writer.reveal_lifecycle(&self.witness.pre_lifecycle)?;
        writer.terminal_lifecycle(&self.witness.post_lifecycle)?;
        writer.rules(&self.witness.rules)?;
        writer.u16(self.witness.fee_config.rake_bps);
        writer.u64(self.witness.fee_config.rake_cap);
        writer.u16(self.witness.fee_config.operator_share_bps);
        writer.field(self.witness.fee_config.operator_recipient)?;
        writer.field(self.witness.fee_config.protocol_recipient)?;
        writer.showdown_ready(&self.witness.ready)?;
        writer.async_transition(&self.witness.async_transition)?;
        Ok(writer.finish())
    }

    pub fn decode_witness_v1(bytes: &[u8]) -> Result<(RelationKind, ShowdownTerminalWitness)> {
        let mut reader = CodecReader::new(bytes, b"AGSDWN01")?;
        let relation = match reader.u8()? {
            1 => RelationKind::ShowdownTerminal,
            2 => RelationKind::ShowdownTerminalRit,
            _ => return Err(invalid("showdown terminal relation tag is invalid")),
        };
        let pre_global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let pre_lifecycle = reader.reveal_lifecycle()?;
        let post_lifecycle = reader.terminal_lifecycle()?;
        let rules = reader.rules()?;
        let fee_config = reader.fee_config()?;
        let ready = reader.showdown_ready()?;
        let async_transition = reader.async_transition()?;
        reader.finish()?;
        Ok((
            relation,
            ShowdownTerminalWitness {
                pre_global,
                seats,
                pre_lifecycle,
                post_lifecycle,
                rules,
                fee_config,
                ready,
                async_transition,
            },
        ))
    }
}

impl PreparedShowdownReady {
    pub fn fields(&self) -> [NativeField; SHOWDOWN_READY_PUBLIC_INPUT_COUNT] {
        self.public.to_console_fields()
    }

    pub fn encode_witness_v1(&self) -> Result<Vec<u8>> {
        if !matches!(
            self.relation,
            RelationKind::ShowdownReady | RelationKind::ShowdownReadyRit
        ) {
            return Err(invalid("showdown READY witness relation is invalid"));
        }
        let mut writer = CodecWriter::new(b"AGSRDY01");
        writer.u8(if self.relation == RelationKind::ShowdownReady {
            1
        } else {
            2
        });
        writer.global(&self.witness.pre_global)?;
        for seat in &self.witness.seats {
            writer.seat(seat)?;
        }
        writer.reveal_lifecycle(&self.witness.pre_lifecycle)?;
        writer.reveal_lifecycle(&self.witness.post_lifecycle)?;
        writer.rules(&self.witness.rules)?;
        writer.round_overlay(&self.witness.pre_overlay)?;
        for card in self.witness.deck {
            writer.u8(card);
        }
        writer.async_transition(&self.witness.async_transition)?;
        Ok(writer.finish())
    }

    pub fn decode_witness_v1(bytes: &[u8]) -> Result<(RelationKind, ShowdownReadyWitness)> {
        let mut reader = CodecReader::new(bytes, b"AGSRDY01")?;
        let relation = match reader.u8()? {
            1 => RelationKind::ShowdownReady,
            2 => RelationKind::ShowdownReadyRit,
            _ => return Err(invalid("showdown READY relation tag is invalid")),
        };
        let pre_global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let pre_lifecycle = reader.reveal_lifecycle()?;
        let post_lifecycle = reader.reveal_lifecycle()?;
        let rules = reader.rules()?;
        let pre_overlay = reader.round_overlay()?;
        let mut deck = [0u8; DECK_SIZE];
        for card in &mut deck {
            *card = reader.u8()?;
        }
        let async_transition = reader.async_transition()?;
        reader.finish()?;
        Ok((
            relation,
            ShowdownReadyWitness {
                pre_global,
                seats,
                pre_lifecycle,
                post_lifecycle,
                rules,
                pre_overlay,
                deck,
                async_transition,
            },
        ))
    }
}

impl PreparedRevealComplete {
    pub fn fields(&self) -> [NativeField; REVEAL_COMPLETE_PUBLIC_INPUT_COUNT] {
        self.public.to_console_fields()
    }

    pub fn encode_witness_v1(&self) -> Result<Vec<u8>> {
        let mut writer = CodecWriter::new(b"AGRCMP01");
        writer.global(&self.witness.pre_global)?;
        for seat in &self.witness.seats {
            writer.seat(seat)?;
        }
        writer.reveal_lifecycle(&self.witness.pre_lifecycle)?;
        writer.rules(&self.witness.rules)?;
        writer.round_overlay(&self.witness.pre_overlay)?;
        for card in self.witness.deck {
            writer.u8(card);
        }
        writer.async_transition(&self.witness.async_transition)?;
        Ok(writer.finish())
    }

    pub fn decode_witness_v1(bytes: &[u8]) -> Result<RevealCompleteWitness> {
        let mut reader = CodecReader::new(bytes, b"AGRCMP01")?;
        let pre_global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let pre_lifecycle = reader.reveal_lifecycle()?;
        let rules = reader.rules()?;
        let pre_overlay = reader.round_overlay()?;
        let mut deck = [0u8; DECK_SIZE];
        for card in &mut deck {
            *card = reader.u8()?;
        }
        let async_transition = reader.async_transition()?;
        reader.finish()?;
        Ok(RevealCompleteWitness {
            pre_global,
            seats,
            pre_lifecycle,
            rules,
            pre_overlay,
            deck,
            async_transition,
        })
    }
}

impl PreparedCallRoundAdvance {
    pub fn parent_fields(&self) -> Vec<NativeField> {
        self.public.to_console_fields().to_vec()
    }

    pub fn overlay_fields(&self) -> Vec<NativeField> {
        self.overlay_public.to_console_fields().to_vec()
    }

    pub fn encode_witness_v1(&self) -> Result<Vec<u8>> {
        let mut writer = CodecWriter::new(b"AGCRND01");
        writer.global(&self.witness.pre_global)?;
        for seat in &self.witness.seats {
            writer.seat(seat)?;
        }
        writer.lifecycle(&self.witness.pre_lifecycle)?;
        writer.reveal_lifecycle(&self.witness.post_lifecycle)?;
        writer.rules(&self.witness.rules)?;
        writer.round_overlay(&self.witness.pre_overlay)?;
        writer.async_transition(&self.witness.async_transition)?;
        Ok(writer.finish())
    }

    pub fn decode_witness_v1(bytes: &[u8]) -> Result<CallRoundAdvanceWitness> {
        let mut reader = CodecReader::new(bytes, b"AGCRND01")?;
        let pre_global = reader.global()?;
        let mut seats = [empty_seat_opening(); MAX_SEATS];
        for seat in &mut seats {
            *seat = reader.seat()?;
        }
        let pre_lifecycle = reader.lifecycle()?;
        let post_lifecycle = reader.reveal_lifecycle()?;
        let rules = reader.rules()?;
        let pre_overlay = reader.round_overlay()?;
        let async_transition = reader.async_transition()?;
        reader.finish()?;
        Ok(CallRoundAdvanceWitness {
            pre_global,
            seats,
            pre_lifecycle,
            post_lifecycle,
            rules,
            pre_overlay,
            async_transition,
        })
    }
}

fn relation_tag(relation: RelationKind) -> Result<u8> {
    match relation {
        RelationKind::CheckContinue => Ok(1),
        RelationKind::CallContinue => Ok(2),
        RelationKind::RaiseContinue => Ok(3),
        RelationKind::BetContinue => Ok(4),
        RelationKind::FoldContinue => Ok(5),
        _ => Err(invalid("continue witness codec received another relation")),
    }
}

fn relation_from_tag(tag: u8) -> Result<RelationKind> {
    match tag {
        1 => Ok(RelationKind::CheckContinue),
        2 => Ok(RelationKind::CallContinue),
        3 => Ok(RelationKind::RaiseContinue),
        4 => Ok(RelationKind::BetContinue),
        5 => Ok(RelationKind::FoldContinue),
        _ => Err(invalid("continue witness relation tag is invalid")),
    }
}

struct CodecWriter {
    bytes: Vec<u8>,
}

impl CodecWriter {
    fn new(magic: &[u8; 8]) -> Self {
        let mut bytes = Vec::with_capacity(1024);
        bytes.extend_from_slice(magic);
        bytes.extend_from_slice(&1u16.to_le_bytes());
        Self { bytes }
    }

    fn finish(self) -> Vec<u8> {
        self.bytes
    }

    fn field(&mut self, value: NativeField) -> Result<()> {
        self.bytes.extend_from_slice(&field_digest(value)?);
        Ok(())
    }

    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }

    fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn rules(&mut self, value: &BettingRules) -> Result<()> {
        self.field(value.table_id)?;
        self.u8(value.max_players);
        self.u64(value.small_blind);
        self.u64(value.big_blind);
        self.u32(value.betting_timeout_blocks);
        self.u32(value.reveal_timeout_blocks);
        self.u8(value.rit_mode);
        self.field(value.other_rules_root)
    }

    fn global(&mut self, value: &BettingGlobal) -> Result<()> {
        self.field(value.table_id)?;
        self.field(value.rules_root)?;
        self.u32(value.hand_id);
        self.u32(value.call_seq);
        self.u8(value.street);
        self.u8(value.current_turn);
        self.u8(value.seat_capacity);
        self.u8(value.button);
        self.u16(value.acted_mask);
        self.u16(value.occupied_mask);
        self.u16(value.live_mask);
        self.u16(value.active_mask);
        self.u16(value.matched_mask);
        self.u16(value.dealt_mask);
        self.u16(value.deck_contributor_mask);
        self.u64(value.current_bet);
        self.u64(value.min_raise);
        self.u64(value.pot);
        self.u64(value.chip_pool);
        self.u8(value.reveal_phase);
        self.u8(value.community_cards_count);
        self.u8(value.cards_dealt);
        self.u8(value.runout_count);
        self.u8(value.shared_prefix_len);
        self.u8(value.second_board_cards_count);
        self.field(value.other_global_root)
    }

    fn seat(&mut self, value: &SeatOpening) -> Result<()> {
        self.field(value.address_commitment)?;
        self.field(value.key_commitment)?;
        self.u64(value.stack);
        self.u64(value.bet);
        self.u64(value.total_bet);
        self.u64(value.pending_addon);
        self.u8(value.status);
        self.bool(value.folded);
        self.bool(value.all_in);
        self.bool(value.occupied);
        Ok(())
    }

    fn lifecycle(&mut self, value: &BettingLifecycle) -> Result<()> {
        self.field(value.table_id)?;
        self.u32(value.hand_id);
        self.u32(value.call_seq);
        self.u8(value.street);
        self.u8(value.current_turn);
        self.u8(value.deadline_subject);
        self.u32(value.timeout_blocks);
        self.field(value.time_bank_root)
    }

    fn reveal_lifecycle(&mut self, value: &RevealLifecycle) -> Result<()> {
        self.field(value.table_id)?;
        self.u32(value.hand_id);
        self.u32(value.call_seq);
        self.u8(value.phase);
        self.u16(value.action_index);
        self.u32(value.timeout_blocks);
        self.field(value.overlay_root)
    }

    fn terminal_lifecycle(&mut self, value: &TerminalLifecycle) -> Result<()> {
        self.field(value.table_id)?;
        self.u32(value.hand_id);
        self.u32(value.call_seq);
        self.u8(value.phase);
        self.field(value.settlement_commitment)?;
        self.field(value.custody_commitment)
    }

    fn round_overlay(&mut self, value: &RoundOverlayState) -> Result<()> {
        self.field(value.opening_root)?;
        self.field(value.economic_state_root)?;
        self.field(value.table_id)?;
        self.u32(value.hand_id);
        self.u16(value.action_index);
        self.u8(value.phase);
        self.u16(value.participant_mask);
        self.u16(value.shuffle_mask);
        self.field(value.deck_lineage_root)?;
        self.field(value.reveal_schedule_root)
    }

    fn showdown_ready(&mut self, value: &ShowdownReadyOpening) -> Result<()> {
        self.field(value.opening_root)?;
        self.field(value.economic_state_root)?;
        self.field(value.table_id)?;
        self.u32(value.hand_id);
        self.u16(value.action_index);
        self.u16(value.participant_mask);
        self.field(value.deck_lineage_root)?;
        self.field(value.reveal_schedule_root)?;
        for card in value.board {
            self.u8(card);
        }
        for card in value.second_board {
            self.u8(card);
        }
        self.u8(value.shared_prefix_len);
        for pair in value.hole_cards {
            self.u8(pair[0]);
            self.u8(pair[1]);
        }
        Ok(())
    }

    fn async_transition(&mut self, value: &AsyncTransition) -> Result<()> {
        self.field(value.table_id)?;
        self.u32(value.hand_id);
        self.u32(value.pre_call_seq);
        self.u32(value.post_call_seq);
        self.field(value.pre_state_root)?;
        self.field(value.post_state_root)?;
        self.field(value.pre_lifecycle_root)?;
        self.field(value.post_lifecycle_root)?;
        self.field(value.pre_overlay_root)?;
        self.field(value.post_overlay_root)?;
        self.u32(value.timeout_blocks);
        self.field(value.circuit_id)?;
        self.field(value.manifest_digest)
    }

    fn next_hand_transition(&mut self, value: &NextHandTransition) -> Result<()> {
        self.field(value.table_id)?;
        self.u32(value.pre_hand_id);
        self.u32(value.post_hand_id);
        self.u32(value.pre_call_seq);
        self.u32(value.post_call_seq);
        self.field(value.pre_state_root)?;
        self.field(value.post_state_root)?;
        self.field(value.pre_lifecycle_root)?;
        self.field(value.post_lifecycle_root)?;
        self.field(value.pre_overlay_root)?;
        self.field(value.post_overlay_root)?;
        self.u32(value.timeout_blocks);
        self.field(value.circuit_id)?;
        self.field(value.manifest_digest)
    }
}

struct CodecReader<'a> {
    cursor: Cursor<&'a [u8]>,
    len: u64,
}

impl<'a> CodecReader<'a> {
    fn new(bytes: &'a [u8], magic: &[u8; 8]) -> Result<Self> {
        let mut cursor = Cursor::new(bytes);
        let mut actual_magic = [0u8; 8];
        cursor
            .read_exact(&mut actual_magic)
            .map_err(|error| invalid(format!("decode codec magic: {error}")))?;
        if &actual_magic != magic {
            return Err(invalid(
                "codec magic differs from the expected artifact type",
            ));
        }
        let mut version = [0u8; 2];
        cursor
            .read_exact(&mut version)
            .map_err(|error| invalid(format!("decode codec version: {error}")))?;
        if u16::from_le_bytes(version) != 1 {
            return Err(invalid("unsupported Aleo game codec version"));
        }
        Ok(Self {
            cursor,
            len: bytes.len() as u64,
        })
    }

    fn finish(self) -> Result<()> {
        if self.cursor.position() != self.len {
            return Err(invalid("codec contains trailing bytes"));
        }
        Ok(())
    }

    fn read<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0u8; N];
        self.cursor
            .read_exact(&mut bytes)
            .map_err(|error| invalid(format!("decode fixed-width value: {error}")))?;
        Ok(bytes)
    }

    fn field(&mut self) -> Result<NativeField> {
        NativeField::read_le(&mut self.cursor)
            .map_err(|error| invalid(format!("decode field: {error}")))
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.read::<1>()?[0])
    }

    fn bool(&mut self) -> Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("codec boolean is not canonical")),
        }
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.read()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.read()?))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.read()?))
    }

    fn rules(&mut self) -> Result<BettingRules> {
        Ok(BettingRules {
            table_id: self.field()?,
            max_players: self.u8()?,
            small_blind: self.u64()?,
            big_blind: self.u64()?,
            betting_timeout_blocks: self.u32()?,
            reveal_timeout_blocks: self.u32()?,
            rit_mode: self.u8()?,
            other_rules_root: self.field()?,
        })
    }

    fn global(&mut self) -> Result<BettingGlobal> {
        Ok(BettingGlobal {
            table_id: self.field()?,
            rules_root: self.field()?,
            hand_id: self.u32()?,
            call_seq: self.u32()?,
            street: self.u8()?,
            current_turn: self.u8()?,
            seat_capacity: self.u8()?,
            button: self.u8()?,
            acted_mask: self.u16()?,
            occupied_mask: self.u16()?,
            live_mask: self.u16()?,
            active_mask: self.u16()?,
            matched_mask: self.u16()?,
            dealt_mask: self.u16()?,
            deck_contributor_mask: self.u16()?,
            current_bet: self.u64()?,
            min_raise: self.u64()?,
            pot: self.u64()?,
            chip_pool: self.u64()?,
            reveal_phase: self.u8()?,
            community_cards_count: self.u8()?,
            cards_dealt: self.u8()?,
            runout_count: self.u8()?,
            shared_prefix_len: self.u8()?,
            second_board_cards_count: self.u8()?,
            other_global_root: self.field()?,
        })
    }

    fn seat(&mut self) -> Result<SeatOpening> {
        Ok(SeatOpening {
            address_commitment: self.field()?,
            key_commitment: self.field()?,
            stack: self.u64()?,
            bet: self.u64()?,
            total_bet: self.u64()?,
            pending_addon: self.u64()?,
            status: self.u8()?,
            folded: self.bool()?,
            all_in: self.bool()?,
            occupied: self.bool()?,
        })
    }

    fn lifecycle(&mut self) -> Result<BettingLifecycle> {
        Ok(BettingLifecycle {
            table_id: self.field()?,
            hand_id: self.u32()?,
            call_seq: self.u32()?,
            street: self.u8()?,
            current_turn: self.u8()?,
            deadline_subject: self.u8()?,
            timeout_blocks: self.u32()?,
            time_bank_root: self.field()?,
        })
    }

    fn reveal_lifecycle(&mut self) -> Result<RevealLifecycle> {
        Ok(RevealLifecycle {
            table_id: self.field()?,
            hand_id: self.u32()?,
            call_seq: self.u32()?,
            phase: self.u8()?,
            action_index: self.u16()?,
            timeout_blocks: self.u32()?,
            overlay_root: self.field()?,
        })
    }

    fn terminal_lifecycle(&mut self) -> Result<TerminalLifecycle> {
        Ok(TerminalLifecycle {
            table_id: self.field()?,
            hand_id: self.u32()?,
            call_seq: self.u32()?,
            phase: self.u8()?,
            settlement_commitment: self.field()?,
            custody_commitment: self.field()?,
        })
    }

    fn fee_config(&mut self) -> Result<FeeConfig> {
        Ok(FeeConfig {
            rake_bps: self.u16()?,
            rake_cap: self.u64()?,
            operator_share_bps: self.u16()?,
            operator_recipient: self.field()?,
            protocol_recipient: self.field()?,
        })
    }

    fn round_overlay(&mut self) -> Result<RoundOverlayState> {
        Ok(RoundOverlayState {
            opening_root: self.field()?,
            economic_state_root: self.field()?,
            table_id: self.field()?,
            hand_id: self.u32()?,
            action_index: self.u16()?,
            phase: self.u8()?,
            participant_mask: self.u16()?,
            shuffle_mask: self.u16()?,
            deck_lineage_root: self.field()?,
            reveal_schedule_root: self.field()?,
        })
    }

    fn showdown_ready(&mut self) -> Result<ShowdownReadyOpening> {
        let opening_root = self.field()?;
        let economic_state_root = self.field()?;
        let table_id = self.field()?;
        let hand_id = self.u32()?;
        let action_index = self.u16()?;
        let participant_mask = self.u16()?;
        let deck_lineage_root = self.field()?;
        let reveal_schedule_root = self.field()?;
        let mut board = [0u8; 5];
        for card in &mut board {
            *card = self.u8()?;
        }
        let mut second_board = [0u8; 5];
        for card in &mut second_board {
            *card = self.u8()?;
        }
        let shared_prefix_len = self.u8()?;
        let mut hole_cards = [[0u8; 2]; MAX_SEATS];
        for pair in &mut hole_cards {
            pair[0] = self.u8()?;
            pair[1] = self.u8()?;
        }
        Ok(ShowdownReadyOpening {
            opening_root,
            economic_state_root,
            table_id,
            hand_id,
            action_index,
            participant_mask,
            deck_lineage_root,
            reveal_schedule_root,
            board,
            second_board,
            shared_prefix_len,
            hole_cards,
        })
    }

    fn async_transition(&mut self) -> Result<AsyncTransition> {
        Ok(AsyncTransition {
            table_id: self.field()?,
            hand_id: self.u32()?,
            pre_call_seq: self.u32()?,
            post_call_seq: self.u32()?,
            pre_state_root: self.field()?,
            post_state_root: self.field()?,
            pre_lifecycle_root: self.field()?,
            post_lifecycle_root: self.field()?,
            pre_overlay_root: self.field()?,
            post_overlay_root: self.field()?,
            timeout_blocks: self.u32()?,
            circuit_id: self.field()?,
            manifest_digest: self.field()?,
        })
    }

    fn next_hand_transition(&mut self) -> Result<NextHandTransition> {
        Ok(NextHandTransition {
            table_id: self.field()?,
            pre_hand_id: self.u32()?,
            post_hand_id: self.u32()?,
            pre_call_seq: self.u32()?,
            post_call_seq: self.u32()?,
            pre_state_root: self.field()?,
            post_state_root: self.field()?,
            pre_lifecycle_root: self.field()?,
            post_lifecycle_root: self.field()?,
            pre_overlay_root: self.field()?,
            post_overlay_root: self.field()?,
            timeout_blocks: self.u32()?,
            circuit_id: self.field()?,
            manifest_digest: self.field()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn fixture() -> BettingTableState {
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
    }

    #[test]
    fn check_updates_the_authoritative_aleo_state_without_a_host_mapping() {
        let state = fixture();
        let prepared = state
            .prepare_continue(BettingAction::Check, NativeField::from_u64(500))
            .unwrap();
        assert_eq!(prepared.relation, RelationKind::CheckContinue);
        assert_eq!(prepared.post_state.global.call_seq, 5);
        assert_eq!(prepared.post_state.global.current_turn, 1);
        assert_eq!(prepared.post_state.global.acted_mask, 1);
        assert_eq!(prepared.pre_head, state.logical_head().unwrap());
        assert_eq!(
            prepared.post_head,
            prepared.post_state.logical_head().unwrap()
        );
        assert_eq!(prepared.public.fields().len(), 21);
        assert_eq!(
            BettingTableState::decode_state_v1(&prepared.post_state.encode_state_v1().unwrap())
                .unwrap(),
            prepared.post_state
        );
        let (relation, witness) =
            PreparedContinue::decode_witness_v1(&prepared.encode_witness_v1().unwrap()).unwrap();
        assert_eq!(relation, prepared.relation);
        assert_eq!(witness, prepared.witness);
    }

    #[test]
    fn round_closing_call_dispatches_directly_to_the_native_round_relation() {
        let mut state = fixture();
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
            .prepare_action(BettingAction::Call, NativeField::from_u64(500))
            .unwrap();
        let PreparedBettingAction::CallRoundAdvance(prepared) = prepared else {
            panic!("closing call must use CallRoundAdvance")
        };
        assert_eq!(prepared.relation, RelationKind::CallRoundAdvance);
        assert_eq!(prepared.public.call_amount, 5);
        assert_eq!(prepared.post_state.global.street, 3);
        assert_eq!(prepared.post_state.global.pot, 15);
        assert_eq!(prepared.parent_fields().len(), 26);
        assert_eq!(prepared.overlay_fields().len(), 19);
        assert_eq!(
            RevealTableState::decode_state_v1(&prepared.post_state.encode_state_v1().unwrap())
                .unwrap(),
            prepared.post_state
        );
        assert_eq!(
            PreparedCallRoundAdvance::decode_witness_v1(&prepared.encode_witness_v1().unwrap())
                .unwrap(),
            prepared.witness
        );

        let completed = prepared
            .post_state
            .prepare_reveal_complete(
                std::array::from_fn(|index| index as u8),
                NativeField::from_u64(500),
            )
            .unwrap();
        assert_eq!(completed.relation, RelationKind::RevealComplete);
        assert_eq!(completed.post_state.global.street, 3);
        assert_eq!(completed.post_state.global.reveal_phase, 0);
        assert_eq!(completed.post_state.global.current_turn, 0);
        assert_eq!(completed.board, [6, 7, 8, u8::MAX, u8::MAX]);
        assert_eq!(completed.fields().len(), REVEAL_COMPLETE_PUBLIC_INPUT_COUNT);
        assert_eq!(
            PreparedRevealComplete::decode_witness_v1(&completed.encode_witness_v1().unwrap())
                .unwrap(),
            completed.witness
        );

        let PreparedBettingAction::Continue(first_check) = completed
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(500))
            .unwrap()
        else {
            panic!("first flop check must remain on the same street")
        };
        let PreparedBettingAction::Continue(second_check) = first_check
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(500))
            .unwrap()
        else {
            panic!("second flop check must remain on the same street")
        };
        let PreparedBettingAction::CheckRoundAdvance(turn_reveal) = second_check
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(500))
            .unwrap()
        else {
            panic!("closing flop check must enter the turn reveal")
        };
        assert_eq!(turn_reveal.post_state.global.street, 4);
        assert_eq!(turn_reveal.post_state.global.community_cards_count, 4);
        assert_eq!(turn_reveal.parent_fields().len(), 25);
        assert_eq!(turn_reveal.overlay_fields().len(), 19);
        assert_eq!(
            PreparedCheckRoundAdvance::decode_witness_v1(&turn_reveal.encode_witness_v1().unwrap())
                .unwrap(),
            turn_reveal.witness
        );
        let turn_betting = turn_reveal
            .post_state
            .prepare_reveal_complete(
                std::array::from_fn(|index| index as u8),
                NativeField::from_u64(500),
            )
            .unwrap();
        assert_eq!(turn_betting.post_state.global.street, 4);
        assert_eq!(turn_betting.post_state.global.reveal_phase, 0);
        assert_eq!(turn_betting.board, [6, 7, 8, 9, u8::MAX]);

        let PreparedBettingAction::Continue(turn_first_check) = turn_betting
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(500))
            .unwrap()
        else {
            panic!("first turn check must remain on the same street")
        };
        let PreparedBettingAction::Continue(turn_second_check) = turn_first_check
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(500))
            .unwrap()
        else {
            panic!("second turn check must remain on the same street")
        };
        let PreparedBettingAction::CheckRoundAdvance(river_reveal) = turn_second_check
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(500))
            .unwrap()
        else {
            panic!("closing turn check must enter the river reveal")
        };
        assert_eq!(river_reveal.post_state.global.street, 5);
        assert_eq!(river_reveal.post_state.global.community_cards_count, 5);
        let ready = river_reveal
            .post_state
            .prepare_showdown_ready(
                std::array::from_fn(|index| index as u8),
                NativeField::from_u64(500),
            )
            .unwrap();
        assert_eq!(ready.relation, RelationKind::ShowdownReady);
        assert_eq!(
            ready.post_state.global.call_seq,
            river_reveal.post_state.global.call_seq + 1
        );
        assert_eq!(
            ready.public.pre_state_root,
            river_reveal.post_state.state_root().unwrap()
        );
        assert_eq!(
            ready.public.post_state_root,
            ready.post_state.state_root().unwrap()
        );
        assert_ne!(ready.public.pre_state_root, ready.public.post_state_root);
        assert_eq!(
            ready.post_state.ready.economic_state_root,
            ready.public.post_state_root
        );
        assert_eq!(ready.fields().len(), SHOWDOWN_READY_PUBLIC_INPUT_COUNT);
        assert_eq!(
            ShowdownReadyTableState::decode_state_v1(&ready.post_state.encode_state_v1().unwrap())
                .unwrap(),
            ready.post_state
        );
        let (relation, witness) =
            PreparedShowdownReady::decode_witness_v1(&ready.encode_witness_v1().unwrap()).unwrap();
        assert_eq!(relation, ready.relation);
        assert_eq!(witness, ready.witness);

        let terminal = ready
            .post_state
            .prepare_showdown_terminal(NativeField::from_u64(500))
            .unwrap();
        assert_eq!(terminal.relation, RelationKind::ShowdownTerminal);
        assert_eq!(terminal.pre_head, ready.post_head);
        assert_eq!(terminal.post_state.global.street, 6);
        assert_eq!(
            terminal.post_state.global.call_seq,
            ready.post_state.global.call_seq + 1
        );
        assert_eq!(terminal.public.pre_state_root, ready.public.post_state_root);
        assert_eq!(terminal.public.gross_pot, 15);
        assert_eq!(
            terminal.fields().len(),
            SHOWDOWN_TERMINAL_PUBLIC_INPUT_COUNT
        );
        assert_eq!(
            TerminalTableState::decode_state_v1(&terminal.post_state.encode_state_v1().unwrap())
                .unwrap(),
            terminal.post_state
        );
        let (relation, witness) =
            PreparedShowdownTerminal::decode_witness_v1(&terminal.encode_witness_v1().unwrap())
                .unwrap();
        assert_eq!(relation, terminal.relation);
        assert_eq!(witness, terminal.witness);

        let next_hand = terminal
            .post_state
            .prepare_next_hand(
                NativeField::from_u64(600),
                std::array::from_fn(|index| (51 - index) as u8),
                NativeField::from_u64(500),
            )
            .unwrap();
        assert_eq!(next_hand.relation, RelationKind::NextHand);
        assert_eq!(next_hand.pre_head, terminal.post_head);
        assert_eq!(next_hand.post_state.global.hand_id, 8);
        assert_eq!(next_hand.post_state.global.call_seq, 0);
        assert_eq!(next_hand.post_state.global.street, 2);
        assert_eq!(next_hand.fields().len(), NEXT_HAND_PUBLIC_INPUT_COUNT);
        assert_eq!(
            PreparedNextHand::decode_witness_v1(&next_hand.encode_witness_v1().unwrap()).unwrap(),
            next_hand.witness
        );
    }

    #[test]
    fn last_live_fold_dispatches_to_confirmed_terminal_and_roundtrips_witness() {
        let mut state = fixture();
        state.global.live_mask = 0b011;
        state.global.active_mask = 0b011;
        state.global.matched_mask = 0b011;
        state.global.pot = 0;
        state.seats[2].folded = true;
        let prepared = state
            .prepare_action(BettingAction::Fold, NativeField::from_u64(700))
            .unwrap();
        let PreparedBettingAction::FoldUncontestedTerminal(prepared) = prepared else {
            panic!("last live fold must use FoldUncontestedTerminal")
        };
        assert_eq!(prepared.relation, RelationKind::FoldUncontestedTerminal);
        assert_eq!(prepared.public.winner_seat, 1);
        assert_eq!(prepared.public.gross_pot, 15);
        assert_eq!(prepared.post_state.global.street, 6);
        assert_eq!(
            prepared.post_state.global.call_seq,
            state.global.call_seq + 1
        );
        assert_eq!(
            prepared.fields().len(),
            FOLD_UNCONTESTED_TERMINAL_PUBLIC_INPUT_COUNT
        );
        assert_eq!(
            PreparedFoldUncontestedTerminal::decode_witness_v1(
                &prepared.encode_witness_v1().unwrap()
            )
            .unwrap(),
            prepared.witness
        );
        assert_eq!(
            TerminalTableState::decode_state_v1(&prepared.post_state.encode_state_v1().unwrap())
                .unwrap(),
            prepared.post_state
        );
    }
}
