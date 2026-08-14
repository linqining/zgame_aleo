use snarkvm_circuit::prelude::*;
use snarkvm_console::{
    network::{MainnetV0, Network},
    types::{Field as ConsoleField, U8 as ConsoleU8, U16 as ConsoleU16, U32 as ConsoleU32},
};

use crate::{
    incremental_state::{
        BettingGlobal, BettingLifecycle, BettingRules, CircuitBettingGlobal, CircuitField, E,
        MAX_SEATS, RevealLifecycle, SeatOpening, assert_eq, assert_equal_when, assert_true,
        compose_state_root, compose_state_root_native, compute_full_seat_root,
        compute_full_seat_root_native, constant, constrain_global, constrain_reveal_global,
        constrain_rules, domain, hash_bet_vector, hash_bet_vector_native, hash_global,
        hash_global_native, hash_lifecycle, hash_lifecycle_native, hash_reveal_global_native,
        hash_reveal_lifecycle, hash_reveal_lifecycle_native, hash_rules, hash_rules_native,
        inject_global, inject_lifecycle, inject_reveal_lifecycle, inject_rules, inject_seats,
        select_mask_bit, u8_constant,
    },
    transition::{
        AsyncTransition, NativeField, hash_async_transition_circuit, inject_async_transition,
    },
};

pub const PROTOCOL_VERSION: u8 = 1;
pub const CHECK_ROUND_ADVANCE_PUBLIC_INPUT_COUNT: usize = 25;
pub const CALL_ROUND_ADVANCE_PUBLIC_INPUT_COUNT: usize = 26;
pub const ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT: usize = 19;
pub const CHECK_ROUND_ADVANCE_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.check-round-advance.incremental.async.v2";
pub const CHECK_ROUND_ADVANCE_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.check-round-advance.incremental.async.v2";
pub const CALL_ROUND_ADVANCE_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.call-round-advance.incremental.async.v2";
pub const CALL_ROUND_ADVANCE_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.call-round-advance.incremental.async.v2";
pub const ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.round-advance-overlay.incremental.async.v2";
pub const ROUND_ADVANCE_OVERLAY_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.round-advance-overlay.incremental.async.v2";
pub const CALL_ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.call-round-advance-overlay.incremental.async.v2";
pub const CALL_ROUND_ADVANCE_OVERLAY_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.call-round-advance-overlay.incremental.async.v2";
pub const ROUND_OVERLAY_STATE_DOMAIN: &str = "zgame.aleo.poker.round-overlay.state.incremental.v1";
pub const ROUND_DEAL_SCHEDULE_DOMAIN: &str = "zgame.aleo.poker.round-overlay.deal-schedule.v2";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoundOverlayState {
    pub opening_root: NativeField,
    /// Economic state at the previous overlay boundary. Same-street betting
    /// relations keep the overlay root stable, while the parent/overlay
    /// statements bind the current economic pre/post roots directly.
    pub economic_state_root: NativeField,
    pub table_id: NativeField,
    pub hand_id: u32,
    pub action_index: u16,
    /// 1 = shuffling, 2 = revealing.
    pub phase: u8,
    pub participant_mask: u16,
    pub shuffle_mask: u16,
    pub deck_lineage_root: NativeField,
    pub reveal_schedule_root: NativeField,
}

impl RoundOverlayState {
    pub fn validate(&self, seat_capacity: u8) -> Result<(), String> {
        if self.opening_root == NativeField::from_u64(0)
            || self.economic_state_root == NativeField::from_u64(0)
            || self.table_id == NativeField::from_u64(0)
            || !matches!(self.phase, 1 | 2)
            || self.deck_lineage_root == NativeField::from_u64(0)
            || self.reveal_schedule_root == NativeField::from_u64(0)
            || !(2..=MAX_SEATS as u8).contains(&seat_capacity)
        {
            return Err("round overlay state is not canonical".into());
        }
        let capacity_mask = (1u16 << seat_capacity) - 1;
        if self.participant_mask & !capacity_mask != 0
            || self.shuffle_mask & !capacity_mask != 0
            || self.participant_mask.count_ones() < 2
            || self.shuffle_mask != self.participant_mask
        {
            return Err("round overlay participant masks are not canonical".into());
        }
        Ok(())
    }

    pub fn digest(&self, seat_capacity: u8) -> Result<NativeField, String> {
        self.validate(seat_capacity)?;
        MainnetV0::hash_psd8(&[
            ConsoleField::new_domain_separator(ROUND_OVERLAY_STATE_DOMAIN),
            self.opening_root,
            self.economic_state_root,
            self.table_id,
            NativeField::from_u32(self.hand_id),
            NativeField::from_u16(self.action_index),
            NativeField::from_u8(self.phase),
            NativeField::from_u16(self.participant_mask),
            NativeField::from_u16(self.shuffle_mask),
            self.deck_lineage_root,
            self.reveal_schedule_root,
        ])
        .map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundAdvanceWitness {
    pub pre_global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub pre_lifecycle: BettingLifecycle,
    pub post_lifecycle: RevealLifecycle,
    pub rules: BettingRules,
    pub pre_overlay: RoundOverlayState,
    pub async_transition: AsyncTransition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRoundAdvanceWitness {
    pub pre_global: BettingGlobal,
    pub seats: [SeatOpening; MAX_SEATS],
    pub pre_lifecycle: BettingLifecycle,
    pub post_lifecycle: RevealLifecycle,
    pub rules: BettingRules,
    pub pre_overlay: RoundOverlayState,
    pub async_transition: AsyncTransition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRoundAdvanceTransition {
    pub post_global: BettingGlobal,
    pub post_seats: [SeatOpening; MAX_SEATS],
    pub post_lifecycle: RevealLifecycle,
    pub post_overlay: RoundOverlayState,
    pub collected_bets: u64,
    pub call_amount: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundAdvanceTransition {
    pub post_global: BettingGlobal,
    pub post_seats: [SeatOpening; MAX_SEATS],
    pub post_lifecycle: RevealLifecycle,
    pub post_overlay: RoundOverlayState,
    pub collected_bets: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRoundAdvancePublicInputs {
    pub protocol_version: u8,
    pub circuit_id: NativeField,
    pub manifest_digest: NativeField,
    pub table_id: NativeField,
    pub hand_id: u32,
    pub pre_call_seq: u32,
    pub post_call_seq: u32,
    pub pre_state_root: NativeField,
    pub post_state_root: NativeField,
    pub pre_lifecycle_root: NativeField,
    pub post_lifecycle_root: NativeField,
    pub rules_root: NativeField,
    pub fee_config_hash: NativeField,
    pub actor_seat: u8,
    pub actor: NativeField,
    pub post_street: u8,
    pub collected_bets: u64,
    pub overlay_action: u16,
    pub overlay_opening_root: NativeField,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub overlay_nullifier: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl CheckRoundAdvancePublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; CHECK_ROUND_ADVANCE_PUBLIC_INPUT_COUNT] {
        [
            NativeField::from_u8(self.protocol_version),
            self.circuit_id,
            self.manifest_digest,
            self.table_id,
            NativeField::from_u32(self.hand_id),
            NativeField::from_u32(self.pre_call_seq),
            NativeField::from_u32(self.post_call_seq),
            self.pre_state_root,
            self.post_state_root,
            self.pre_lifecycle_root,
            self.post_lifecycle_root,
            self.rules_root,
            self.fee_config_hash,
            NativeField::from_u8(self.actor_seat),
            self.actor,
            NativeField::from_u8(self.post_street),
            NativeField::from_u64(self.collected_bets),
            NativeField::from_u16(self.overlay_action),
            self.overlay_opening_root,
            self.pre_overlay_root,
            self.post_overlay_root,
            self.overlay_nullifier,
            NativeField::from_u32(self.timeout_blocks),
            self.transition_commitment,
            self.nullifier,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRoundAdvancePublicInputs {
    pub protocol_version: u8,
    pub circuit_id: NativeField,
    pub manifest_digest: NativeField,
    pub table_id: NativeField,
    pub hand_id: u32,
    pub pre_call_seq: u32,
    pub post_call_seq: u32,
    pub pre_state_root: NativeField,
    pub post_state_root: NativeField,
    pub pre_lifecycle_root: NativeField,
    pub post_lifecycle_root: NativeField,
    pub rules_root: NativeField,
    pub fee_config_hash: NativeField,
    pub actor_seat: u8,
    pub actor: NativeField,
    pub call_amount: u64,
    pub post_street: u8,
    pub collected_bets: u64,
    pub overlay_action: u16,
    pub overlay_opening_root: NativeField,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub overlay_nullifier: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl CallRoundAdvancePublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; CALL_ROUND_ADVANCE_PUBLIC_INPUT_COUNT] {
        [
            NativeField::from_u8(self.protocol_version),
            self.circuit_id,
            self.manifest_digest,
            self.table_id,
            NativeField::from_u32(self.hand_id),
            NativeField::from_u32(self.pre_call_seq),
            NativeField::from_u32(self.post_call_seq),
            self.pre_state_root,
            self.post_state_root,
            self.pre_lifecycle_root,
            self.post_lifecycle_root,
            self.rules_root,
            self.fee_config_hash,
            NativeField::from_u8(self.actor_seat),
            self.actor,
            NativeField::from_u64(self.call_amount),
            NativeField::from_u8(self.post_street),
            NativeField::from_u64(self.collected_bets),
            NativeField::from_u16(self.overlay_action),
            self.overlay_opening_root,
            self.pre_overlay_root,
            self.post_overlay_root,
            self.overlay_nullifier,
            NativeField::from_u32(self.timeout_blocks),
            self.transition_commitment,
            self.nullifier,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundAdvanceOverlayPublicInputs {
    pub protocol_version: u8,
    pub circuit_id: NativeField,
    pub manifest_digest: NativeField,
    pub table_id: NativeField,
    pub hand_id: u32,
    pub pre_call_seq: u32,
    pub post_call_seq: u32,
    pub pre_state_root: NativeField,
    pub post_state_root: NativeField,
    pub pre_lifecycle_root: NativeField,
    pub post_lifecycle_root: NativeField,
    pub post_street: u8,
    pub action_index: u16,
    pub opening_root: NativeField,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRoundAdvanceOverlayPublicInputs {
    pub protocol_version: u8,
    pub circuit_id: NativeField,
    pub manifest_digest: NativeField,
    pub table_id: NativeField,
    pub hand_id: u32,
    pub pre_call_seq: u32,
    pub post_call_seq: u32,
    pub pre_state_root: NativeField,
    pub post_state_root: NativeField,
    pub pre_lifecycle_root: NativeField,
    pub post_lifecycle_root: NativeField,
    pub post_street: u8,
    pub action_index: u16,
    pub opening_root: NativeField,
    pub pre_overlay_root: NativeField,
    pub post_overlay_root: NativeField,
    pub timeout_blocks: u32,
    pub transition_commitment: NativeField,
    pub nullifier: NativeField,
}

impl CallRoundAdvanceOverlayPublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT] {
        [
            NativeField::from_u8(self.protocol_version),
            self.circuit_id,
            self.manifest_digest,
            self.table_id,
            NativeField::from_u32(self.hand_id),
            NativeField::from_u32(self.pre_call_seq),
            NativeField::from_u32(self.post_call_seq),
            self.pre_state_root,
            self.post_state_root,
            self.pre_lifecycle_root,
            self.post_lifecycle_root,
            NativeField::from_u8(self.post_street),
            NativeField::from_u16(self.action_index),
            self.opening_root,
            self.pre_overlay_root,
            self.post_overlay_root,
            NativeField::from_u32(self.timeout_blocks),
            self.transition_commitment,
            self.nullifier,
        ]
    }
}

impl RoundAdvanceOverlayPublicInputs {
    pub fn to_console_fields(&self) -> [NativeField; ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT] {
        [
            NativeField::from_u8(self.protocol_version),
            self.circuit_id,
            self.manifest_digest,
            self.table_id,
            NativeField::from_u32(self.hand_id),
            NativeField::from_u32(self.pre_call_seq),
            NativeField::from_u32(self.post_call_seq),
            self.pre_state_root,
            self.post_state_root,
            self.pre_lifecycle_root,
            self.post_lifecycle_root,
            NativeField::from_u8(self.post_street),
            NativeField::from_u16(self.action_index),
            self.opening_root,
            self.pre_overlay_root,
            self.post_overlay_root,
            NativeField::from_u32(self.timeout_blocks),
            self.transition_commitment,
            self.nullifier,
        ]
    }
}

pub fn check_round_advance_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(CHECK_ROUND_ADVANCE_CIRCUIT_ID_DOMAIN)
}

pub fn call_round_advance_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(CALL_ROUND_ADVANCE_CIRCUIT_ID_DOMAIN)
}

pub fn round_advance_overlay_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN)
}

pub fn call_round_advance_overlay_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(CALL_ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN)
}

pub fn round_deal_schedule_root_native(
    table_id: NativeField,
    hand_id: u32,
    participant_mask: u16,
    opening_root: NativeField,
    lineage: NativeField,
) -> Result<NativeField, String> {
    if table_id == NativeField::from_u64(0)
        || participant_mask.count_ones() < 2
        || opening_root == NativeField::from_u64(0)
        || lineage == NativeField::from_u64(0)
    {
        return Err("round deal schedule identity is not canonical".into());
    }
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(ROUND_DEAL_SCHEDULE_DOMAIN),
        table_id,
        NativeField::from_u32(hand_id),
        NativeField::from_u16(participant_mask),
        opening_root,
        lineage,
    ])
    .map_err(|error| error.to_string())
}

fn derive_round(
    witness: &RoundAdvanceWitness,
    validate_envelope: bool,
) -> Result<
    (
        BettingGlobal,
        [SeatOpening; MAX_SEATS],
        u64,
        RoundOverlayState,
    ),
    String,
> {
    witness.pre_global.validate()?;
    witness
        .pre_lifecycle
        .validate(witness.pre_global.seat_capacity)?;
    witness.rules.validate()?;
    let pre = witness.pre_global;
    let capacity = usize::from(pre.seat_capacity);
    let capacity_mask = (1u16 << pre.seat_capacity) - 1;
    let actor = usize::from(pre.current_turn);
    let actor_bit = 1u16 << actor;
    if hash_rules_native(&witness.rules)? != pre.rules_root
        || witness.rules.table_id != pre.table_id
        || witness.rules.max_players != pre.seat_capacity
        || witness.pre_lifecycle.table_id != pre.table_id
        || witness.pre_lifecycle.hand_id != pre.hand_id
        || witness.pre_lifecycle.call_seq != pre.call_seq
        || witness.pre_lifecycle.street != pre.street
        || witness.pre_lifecycle.current_turn != pre.current_turn
        || witness.pre_lifecycle.timeout_blocks != witness.rules.betting_timeout_blocks
        || !(2..=4).contains(&pre.street)
        || pre.live_mask.count_ones() < 2
        || pre.active_mask & actor_bit == 0
        || pre.matched_mask & actor_bit == 0
        || pre.acted_mask & actor_bit != 0
    {
        return Err("round advance pre-state is not the final canonical check".into());
    }
    let mut collected = 0u64;
    for index in 0..MAX_SEATS {
        let seat = &witness.seats[index];
        let bit = 1u16 << index;
        if index >= capacity {
            if seat.address_commitment != NativeField::from_u64(0)
                || seat.key_commitment != NativeField::from_u64(0)
                || seat.stack != 0
                || seat.bet != 0
                || seat.total_bet != 0
                || seat.pending_addon != 0
                || seat.status != 0
                || seat.folded
                || seat.all_in
                || seat.occupied
            {
                return Err("round seat array is not canonically padded".into());
            }
            continue;
        }
        if seat.occupied != (pre.occupied_mask & bit != 0)
            || (!seat.occupied
                && (seat.address_commitment != NativeField::from_u64(0)
                    || seat.key_commitment != NativeField::from_u64(0)
                    || seat.stack != 0
                    || seat.bet != 0
                    || seat.total_bet != 0
                    || seat.pending_addon != 0
                    || seat.status != 0
                    || seat.folded
                    || seat.all_in))
            || (pre.live_mask & bit != 0) != (seat.occupied && !seat.folded)
            || (pre.active_mask & bit != 0)
                != (seat.occupied && !seat.folded && !seat.all_in && seat.status == 2)
            || (pre.active_mask & bit != 0 && seat.bet != pre.current_bet)
            || (pre.matched_mask & bit != 0)
                != (pre.active_mask & bit != 0 && seat.bet == pre.current_bet)
        {
            return Err("round seat openings differ from authenticated masks".into());
        }
        if pre.active_mask & bit != 0 && index != actor && pre.acted_mask & bit == 0 {
            return Err("round advance skipped an active seat action".into());
        }
        collected = collected
            .checked_add(seat.bet)
            .ok_or("collected bets overflow")?;
    }
    if pre.occupied_mask & !capacity_mask != 0 {
        return Err("occupied mask exceeds capacity".into());
    }
    let pre_cards = pre.dealt_mask.count_ones() as u8 * 2
        + pre.community_cards_count
        + if pre.runout_count == 2 {
            pre.second_board_cards_count
                .checked_sub(pre.shared_prefix_len)
                .ok_or("second board precedes shared prefix")?
        } else {
            0
        };
    if pre.cards_dealt != pre_cards {
        return Err("pre cards_dealt differs from the committed board schedule".into());
    }
    let post_street = pre.street + 1;
    let actionable = pre.active_mask.count_ones();
    let activate_rit = witness.rules.rit_mode == 1
        && pre.runout_count == 1
        && pre.community_cards_count < 5
        && actionable <= 1;
    let post_runout = if activate_rit { 2 } else { pre.runout_count };
    let post_shared = if activate_rit {
        pre.community_cards_count
    } else {
        pre.shared_prefix_len
    };
    let reveal_cards = if pre.street == 2 { 3 } else { 1 };
    let post_community = pre
        .community_cards_count
        .checked_add(reveal_cards)
        .ok_or("primary board card count overflow")?;
    let post_second = if activate_rit {
        pre.community_cards_count
            .checked_add(reveal_cards)
            .ok_or("second board card count overflow")?
    } else if pre.runout_count == 2 {
        pre.second_board_cards_count
            .checked_add(reveal_cards)
            .ok_or("second board card count overflow")?
    } else {
        0
    };
    let post_cards = pre_cards
        .checked_add(reveal_cards * post_runout)
        .ok_or("post cards_dealt overflow")?;
    let mut post = pre;
    post.call_seq = post
        .call_seq
        .checked_add(1)
        .ok_or("round sequence overflow")?;
    post.street = post_street;
    post.current_turn = u8::MAX;
    post.acted_mask |= actor_bit;
    post.current_bet = 0;
    post.min_raise = 0;
    post.pot = post.pot.checked_add(collected).ok_or("pot overflow")?;
    post.reveal_phase = post_street;
    post.community_cards_count = post_community;
    post.cards_dealt = post_cards;
    post.runout_count = post_runout;
    post.shared_prefix_len = post_shared;
    post.second_board_cards_count = post_second;
    hash_reveal_global_native(&post)?;

    let mut post_seats = witness.seats;
    for seat in post_seats.iter_mut().take(capacity) {
        seat.bet = 0;
    }
    let pre_seat_root = compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?;
    let pre_state = compose_state_root_native(
        hash_global_native(&pre)?,
        pre_seat_root,
        hash_bet_vector_native(pre.seat_capacity, &witness.seats.map(|seat| seat.bet))?,
    )?;
    let post_seat_root = compute_full_seat_root_native(&post_seats, post.seat_capacity)?;
    let post_state = compose_state_root_native(
        hash_reveal_global_native(&post)?,
        post_seat_root,
        hash_bet_vector_native(post.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    witness.pre_overlay.validate(pre.seat_capacity)?;
    let pre_overlay_root = witness.pre_overlay.digest(pre.seat_capacity)?;
    if witness.pre_overlay.table_id != pre.table_id
        || witness.pre_overlay.hand_id != pre.hand_id
        || witness.pre_overlay.participant_mask != pre.deck_contributor_mask
        || witness.pre_overlay.reveal_schedule_root
            != round_deal_schedule_root_native(
                post.table_id,
                post.hand_id,
                post.deck_contributor_mask,
                witness.pre_overlay.opening_root,
                witness.pre_overlay.deck_lineage_root,
            )?
    {
        return Err("round overlay opening is spliced from the parent state".into());
    }
    let post_overlay = RoundOverlayState {
        economic_state_root: post_state,
        action_index: witness
            .pre_overlay
            .action_index
            .checked_add(1)
            .ok_or("overlay action overflow")?,
        phase: 2,
        ..witness.pre_overlay
    };
    let post_overlay_root = post_overlay.digest(post.seat_capacity)?;
    let expected_post_lifecycle = RevealLifecycle {
        table_id: post.table_id,
        hand_id: post.hand_id,
        call_seq: post.call_seq,
        phase: post.street,
        action_index: post_overlay.action_index,
        timeout_blocks: witness.rules.reveal_timeout_blocks,
        overlay_root: post_overlay_root,
    };
    if validate_envelope {
        if witness.post_lifecycle != expected_post_lifecycle {
            return Err("post reveal lifecycle differs from round output".into());
        }
        let pre_lifecycle = hash_lifecycle_native(&witness.pre_lifecycle, pre.seat_capacity)?;
        let post_lifecycle = hash_reveal_lifecycle_native(&witness.post_lifecycle)?;
        let transition = &witness.async_transition;
        transition.validate()?;
        if transition.circuit_id != check_round_advance_circuit_id()
            || transition.table_id != pre.table_id
            || transition.hand_id != pre.hand_id
            || transition.pre_call_seq != pre.call_seq
            || transition.post_call_seq != post.call_seq
            || transition.pre_state_root != pre_state
            || transition.post_state_root != post_state
            || transition.pre_lifecycle_root != pre_lifecycle
            || transition.post_lifecycle_root != post_lifecycle
            || transition.pre_overlay_root != pre_overlay_root
            || transition.post_overlay_root != post_overlay_root
            || transition.timeout_blocks != witness.rules.reveal_timeout_blocks
        {
            return Err("round async transition differs from its openings".into());
        }
    }
    Ok((post, post_seats, collected, post_overlay))
}

fn derive_call_round(
    witness: &CallRoundAdvanceWitness,
    validate_envelope: bool,
) -> Result<
    (
        BettingGlobal,
        [SeatOpening; MAX_SEATS],
        u64,
        RoundOverlayState,
        u64,
        RevealLifecycle,
    ),
    String,
> {
    witness.pre_global.validate()?;
    witness
        .pre_lifecycle
        .validate(witness.pre_global.seat_capacity)?;
    witness.rules.validate()?;
    let pre = witness.pre_global;
    let capacity = usize::from(pre.seat_capacity);
    let capacity_mask = (1u16 << pre.seat_capacity) - 1;
    let actor = usize::from(pre.current_turn);
    let actor_bit = 1u16 << actor;
    if hash_rules_native(&witness.rules)? != pre.rules_root
        || witness.rules.table_id != pre.table_id
        || witness.rules.max_players != pre.seat_capacity
        || witness.pre_lifecycle.table_id != pre.table_id
        || witness.pre_lifecycle.hand_id != pre.hand_id
        || witness.pre_lifecycle.call_seq != pre.call_seq
        || witness.pre_lifecycle.street != pre.street
        || witness.pre_lifecycle.current_turn != pre.current_turn
        || witness.pre_lifecycle.timeout_blocks != witness.rules.betting_timeout_blocks
        || !(2..=4).contains(&pre.street)
        || pre.live_mask.count_ones() < 2
        || pre.active_mask & actor_bit == 0
        || pre.matched_mask & actor_bit != 0
        || pre.acted_mask & actor_bit != 0
    {
        return Err("call round advance pre-state is not a canonical closing call".into());
    }
    for index in 0..MAX_SEATS {
        let seat = &witness.seats[index];
        let bit = 1u16 << index;
        if index >= capacity {
            if seat.address_commitment != NativeField::from_u64(0)
                || seat.key_commitment != NativeField::from_u64(0)
                || seat.stack != 0
                || seat.bet != 0
                || seat.total_bet != 0
                || seat.pending_addon != 0
                || seat.status != 0
                || seat.folded
                || seat.all_in
                || seat.occupied
            {
                return Err("call round seat array is not canonically padded".into());
            }
            continue;
        }
        let active = pre.active_mask & bit != 0;
        if seat.occupied != (pre.occupied_mask & bit != 0)
            || (!seat.occupied
                && (seat.address_commitment != NativeField::from_u64(0)
                    || seat.key_commitment != NativeField::from_u64(0)
                    || seat.stack != 0
                    || seat.bet != 0
                    || seat.total_bet != 0
                    || seat.pending_addon != 0
                    || seat.status != 0
                    || seat.folded
                    || seat.all_in))
            || (pre.live_mask & bit != 0) != (seat.occupied && !seat.folded)
            || active != (seat.occupied && !seat.folded && !seat.all_in && seat.status == 2)
            || (pre.matched_mask & bit != 0) != (active && seat.bet == pre.current_bet)
            || (active && index != actor && seat.bet != pre.current_bet)
            || (active && index != actor && pre.acted_mask & bit == 0)
        {
            return Err("call round seat openings differ from authenticated masks".into());
        }
    }
    if pre.occupied_mask & !capacity_mask != 0 {
        return Err("occupied mask exceeds capacity".into());
    }
    let actor_pre = witness.seats[actor];
    if actor_pre.bet >= pre.current_bet {
        return Err("call round advance requires chips to be owed".into());
    }
    let owed = pre.current_bet - actor_pre.bet;
    let call_amount = owed.min(actor_pre.stack);
    if call_amount == 0 {
        return Err("call round advance amount is zero".into());
    }
    let mut action_seats = witness.seats;
    let actor_all_in = {
        let actor_post = &mut action_seats[actor];
        actor_post.stack = actor_post
            .stack
            .checked_sub(call_amount)
            .ok_or("call round stack underflow")?;
        actor_post.bet = actor_post
            .bet
            .checked_add(call_amount)
            .ok_or("call round bet overflow")?;
        actor_post.total_bet = actor_post
            .total_bet
            .checked_add(call_amount)
            .ok_or("call round total bet overflow")?;
        actor_post.all_in = actor_post.stack == 0;
        actor_post.status = if actor_post.all_in { 4 } else { 2 };
        actor_post.all_in
    };

    let collected = action_seats
        .iter()
        .take(capacity)
        .try_fold(0u64, |sum, seat| {
            sum.checked_add(seat.bet).ok_or("collected bets overflow")
        })?;
    let pre_cards = pre.dealt_mask.count_ones() as u8 * 2
        + pre.community_cards_count
        + if pre.runout_count == 2 {
            pre.second_board_cards_count
                .checked_sub(pre.shared_prefix_len)
                .ok_or("second board precedes shared prefix")?
        } else {
            0
        };
    if pre.cards_dealt != pre_cards {
        return Err("pre cards_dealt differs from the committed board schedule".into());
    }
    let post_street = pre.street + 1;
    let mut post_active_mask = pre.active_mask;
    let mut post_matched_mask = pre.matched_mask;
    if actor_all_in {
        post_active_mask &= !actor_bit;
        post_matched_mask &= !actor_bit;
    } else {
        post_matched_mask |= actor_bit;
    }
    let actionable = post_active_mask.count_ones();
    let activate_rit = witness.rules.rit_mode == 1
        && pre.runout_count == 1
        && pre.community_cards_count < 5
        && actionable <= 1;
    let post_runout = if activate_rit { 2 } else { pre.runout_count };
    let post_shared = if activate_rit {
        pre.community_cards_count
    } else {
        pre.shared_prefix_len
    };
    let reveal_cards = if pre.street == 2 { 3 } else { 1 };
    let post_community = pre
        .community_cards_count
        .checked_add(reveal_cards)
        .ok_or("primary board card count overflow")?;
    let post_second = if activate_rit {
        pre.community_cards_count
            .checked_add(reveal_cards)
            .ok_or("second board card count overflow")?
    } else if pre.runout_count == 2 {
        pre.second_board_cards_count
            .checked_add(reveal_cards)
            .ok_or("second board card count overflow")?
    } else {
        0
    };
    let post_cards = pre_cards
        .checked_add(reveal_cards * post_runout)
        .ok_or("post cards_dealt overflow")?;
    let mut post = pre;
    post.call_seq = post
        .call_seq
        .checked_add(1)
        .ok_or("round sequence overflow")?;
    post.street = post_street;
    post.current_turn = u8::MAX;
    post.acted_mask |= actor_bit;
    post.active_mask = post_active_mask;
    post.matched_mask = post_matched_mask;
    post.current_bet = 0;
    post.min_raise = 0;
    post.pot = post.pot.checked_add(collected).ok_or("pot overflow")?;
    post.reveal_phase = post_street;
    post.community_cards_count = post_community;
    post.cards_dealt = post_cards;
    post.runout_count = post_runout;
    post.shared_prefix_len = post_shared;
    post.second_board_cards_count = post_second;
    hash_reveal_global_native(&post)?;

    let mut post_seats = action_seats;
    for seat in post_seats.iter_mut().take(capacity) {
        seat.bet = 0;
    }
    let pre_seat_root = compute_full_seat_root_native(&witness.seats, pre.seat_capacity)?;
    let pre_state = compose_state_root_native(
        hash_global_native(&pre)?,
        pre_seat_root,
        hash_bet_vector_native(pre.seat_capacity, &witness.seats.map(|seat| seat.bet))?,
    )?;
    let post_seat_root = compute_full_seat_root_native(&post_seats, post.seat_capacity)?;
    let post_state = compose_state_root_native(
        hash_reveal_global_native(&post)?,
        post_seat_root,
        hash_bet_vector_native(post.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    witness.pre_overlay.validate(pre.seat_capacity)?;
    let pre_overlay_root = witness.pre_overlay.digest(pre.seat_capacity)?;
    if witness.pre_overlay.table_id != pre.table_id
        || witness.pre_overlay.hand_id != pre.hand_id
        || witness.pre_overlay.participant_mask != pre.deck_contributor_mask
        || witness.pre_overlay.reveal_schedule_root
            != round_deal_schedule_root_native(
                post.table_id,
                post.hand_id,
                post.deck_contributor_mask,
                witness.pre_overlay.opening_root,
                witness.pre_overlay.deck_lineage_root,
            )?
    {
        return Err("call round overlay opening is spliced from the parent state".into());
    }
    let post_overlay = RoundOverlayState {
        economic_state_root: post_state,
        action_index: witness
            .pre_overlay
            .action_index
            .checked_add(1)
            .ok_or("overlay action overflow")?,
        phase: 2,
        ..witness.pre_overlay
    };
    let post_overlay_root = post_overlay.digest(post.seat_capacity)?;
    let expected_post_lifecycle = RevealLifecycle {
        table_id: post.table_id,
        hand_id: post.hand_id,
        call_seq: post.call_seq,
        phase: post.street,
        action_index: post_overlay.action_index,
        timeout_blocks: witness.rules.reveal_timeout_blocks,
        overlay_root: post_overlay_root,
    };
    let pre_lifecycle = hash_lifecycle_native(&witness.pre_lifecycle, pre.seat_capacity)?;
    if validate_envelope {
        if witness.post_lifecycle != expected_post_lifecycle {
            return Err("post reveal lifecycle differs from call round output".into());
        }
        let post_lifecycle = hash_reveal_lifecycle_native(&witness.post_lifecycle)?;
        let transition = &witness.async_transition;
        transition.validate()?;
        if transition.circuit_id != call_round_advance_circuit_id()
            || transition.table_id != pre.table_id
            || transition.hand_id != pre.hand_id
            || transition.pre_call_seq != pre.call_seq
            || transition.post_call_seq != post.call_seq
            || transition.pre_state_root != pre_state
            || transition.post_state_root != post_state
            || transition.pre_lifecycle_root != pre_lifecycle
            || transition.post_lifecycle_root != post_lifecycle
            || transition.pre_overlay_root != pre_overlay_root
            || transition.post_overlay_root != post_overlay_root
            || transition.timeout_blocks != witness.rules.reveal_timeout_blocks
        {
            return Err("call round async transition differs from its openings".into());
        }
    }
    Ok((
        post,
        post_seats,
        collected,
        post_overlay,
        call_amount,
        expected_post_lifecycle,
    ))
}

/// Build the exact native witness and post-opening for a closing Call. This is
/// the single product entry point for the round-boundary semantics; callers do
/// not reconstruct reveal state, overlay roots, or transition commitments.
pub fn prepare_call_round_advance_native(
    pre_global: BettingGlobal,
    seats: [SeatOpening; MAX_SEATS],
    pre_lifecycle: BettingLifecycle,
    rules: BettingRules,
    pre_overlay: RoundOverlayState,
    manifest_digest: NativeField,
) -> Result<(CallRoundAdvanceWitness, CallRoundAdvanceTransition), String> {
    if manifest_digest == NativeField::from_u64(0) {
        return Err("call round deployment manifest digest is zero".into());
    }
    let zero = NativeField::from_u64(0);
    let provisional = CallRoundAdvanceWitness {
        pre_global,
        seats,
        pre_lifecycle,
        post_lifecycle: RevealLifecycle {
            table_id: zero,
            hand_id: 0,
            call_seq: 0,
            phase: 0,
            action_index: 0,
            timeout_blocks: 0,
            overlay_root: zero,
        },
        rules,
        pre_overlay,
        async_transition: AsyncTransition {
            table_id: zero,
            hand_id: 0,
            pre_call_seq: 0,
            post_call_seq: 0,
            pre_state_root: zero,
            post_state_root: zero,
            pre_lifecycle_root: zero,
            post_lifecycle_root: zero,
            pre_overlay_root: zero,
            post_overlay_root: zero,
            timeout_blocks: 0,
            circuit_id: zero,
            manifest_digest,
        },
    };
    let (post_global, post_seats, collected_bets, post_overlay, call_amount, post_lifecycle) =
        derive_call_round(&provisional, false)?;
    let pre_state_root = compose_state_root_native(
        hash_global_native(&pre_global)?,
        compute_full_seat_root_native(&seats, pre_global.seat_capacity)?,
        hash_bet_vector_native(pre_global.seat_capacity, &seats.map(|seat| seat.bet))?,
    )?;
    let post_state_root = compose_state_root_native(
        hash_reveal_global_native(&post_global)?,
        compute_full_seat_root_native(&post_seats, post_global.seat_capacity)?,
        hash_bet_vector_native(post_global.seat_capacity, &[0; MAX_SEATS])?,
    )?;
    let async_transition = AsyncTransition {
        table_id: pre_global.table_id,
        hand_id: pre_global.hand_id,
        pre_call_seq: pre_global.call_seq,
        post_call_seq: post_global.call_seq,
        pre_state_root,
        post_state_root,
        pre_lifecycle_root: hash_lifecycle_native(&pre_lifecycle, pre_global.seat_capacity)?,
        post_lifecycle_root: hash_reveal_lifecycle_native(&post_lifecycle)?,
        pre_overlay_root: pre_overlay.digest(pre_global.seat_capacity)?,
        post_overlay_root: post_overlay.digest(post_global.seat_capacity)?,
        timeout_blocks: rules.reveal_timeout_blocks,
        circuit_id: call_round_advance_circuit_id(),
        manifest_digest,
    };
    let witness = CallRoundAdvanceWitness {
        post_lifecycle,
        async_transition,
        ..provisional
    };
    derive_call_round(&witness, true)?;
    Ok((
        witness,
        CallRoundAdvanceTransition {
            post_global,
            post_seats,
            post_lifecycle,
            post_overlay,
            collected_bets,
            call_amount,
        },
    ))
}

/// Build the exact native witness and post-opening for a closing Check.
pub fn prepare_check_round_advance_native(
    pre_global: BettingGlobal,
    seats: [SeatOpening; MAX_SEATS],
    pre_lifecycle: BettingLifecycle,
    rules: BettingRules,
    pre_overlay: RoundOverlayState,
    manifest_digest: NativeField,
) -> Result<(RoundAdvanceWitness, RoundAdvanceTransition), String> {
    if manifest_digest == NativeField::from_u64(0) {
        return Err("check round deployment manifest digest is zero".into());
    }
    let zero = NativeField::from_u64(0);
    let provisional = RoundAdvanceWitness {
        pre_global,
        seats,
        pre_lifecycle,
        post_lifecycle: RevealLifecycle {
            table_id: zero,
            hand_id: 0,
            call_seq: 0,
            phase: 0,
            action_index: 0,
            timeout_blocks: 0,
            overlay_root: zero,
        },
        rules,
        pre_overlay,
        async_transition: AsyncTransition {
            table_id: zero,
            hand_id: 0,
            pre_call_seq: 0,
            post_call_seq: 0,
            pre_state_root: zero,
            post_state_root: zero,
            pre_lifecycle_root: zero,
            post_lifecycle_root: zero,
            pre_overlay_root: zero,
            post_overlay_root: zero,
            timeout_blocks: 0,
            circuit_id: zero,
            manifest_digest,
        },
    };
    let (post_global, post_seats, collected_bets, post_overlay) =
        derive_round(&provisional, false)?;
    let post_lifecycle = RevealLifecycle {
        table_id: post_global.table_id,
        hand_id: post_global.hand_id,
        call_seq: post_global.call_seq,
        phase: post_global.street,
        action_index: post_overlay.action_index,
        timeout_blocks: rules.reveal_timeout_blocks,
        overlay_root: post_overlay.digest(post_global.seat_capacity)?,
    };
    let async_transition = AsyncTransition {
        table_id: pre_global.table_id,
        hand_id: pre_global.hand_id,
        pre_call_seq: pre_global.call_seq,
        post_call_seq: post_global.call_seq,
        pre_state_root: compose_state_root_native(
            hash_global_native(&pre_global)?,
            compute_full_seat_root_native(&seats, pre_global.seat_capacity)?,
            hash_bet_vector_native(pre_global.seat_capacity, &seats.map(|seat| seat.bet))?,
        )?,
        post_state_root: compose_state_root_native(
            hash_reveal_global_native(&post_global)?,
            compute_full_seat_root_native(&post_seats, post_global.seat_capacity)?,
            hash_bet_vector_native(post_global.seat_capacity, &[0; MAX_SEATS])?,
        )?,
        pre_lifecycle_root: hash_lifecycle_native(&pre_lifecycle, pre_global.seat_capacity)?,
        post_lifecycle_root: hash_reveal_lifecycle_native(&post_lifecycle)?,
        pre_overlay_root: pre_overlay.digest(pre_global.seat_capacity)?,
        post_overlay_root: post_overlay.digest(post_global.seat_capacity)?,
        timeout_blocks: rules.reveal_timeout_blocks,
        circuit_id: check_round_advance_circuit_id(),
        manifest_digest,
    };
    let witness = RoundAdvanceWitness {
        post_lifecycle,
        async_transition,
        ..provisional
    };
    derive_round(&witness, true)?;
    Ok((
        witness,
        RoundAdvanceTransition {
            post_global,
            post_seats,
            post_lifecycle,
            post_overlay,
            collected_bets,
        },
    ))
}

fn overlay_nullifier(public: &RoundAdvanceOverlayPublicInputs) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(
        ROUND_ADVANCE_OVERLAY_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..18].iter().copied());
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

fn parent_nullifier(public: &CheckRoundAdvancePublicInputs) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(
        CHECK_ROUND_ADVANCE_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..24].iter().copied());
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

fn call_overlay_nullifier(
    public: &CallRoundAdvanceOverlayPublicInputs,
) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(
        CALL_ROUND_ADVANCE_OVERLAY_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..18].iter().copied());
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

fn call_parent_nullifier(public: &CallRoundAdvancePublicInputs) -> Result<NativeField, String> {
    let mut fields = vec![ConsoleField::new_domain_separator(
        CALL_ROUND_ADVANCE_NULLIFIER_DOMAIN,
    )];
    fields.extend(public.to_console_fields()[1..25].iter().copied());
    MainnetV0::hash_psd8(&fields).map_err(|error| error.to_string())
}

pub fn derive_round_advance_overlay_public_inputs(
    witness: &RoundAdvanceWitness,
) -> Result<RoundAdvanceOverlayPublicInputs, String> {
    let (post, _, _, post_overlay) = derive_round(witness, true)?;
    let transition = &witness.async_transition;
    let mut public = RoundAdvanceOverlayPublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: round_advance_overlay_circuit_id(),
        manifest_digest: transition.manifest_digest,
        table_id: transition.table_id,
        hand_id: transition.hand_id,
        pre_call_seq: transition.pre_call_seq,
        post_call_seq: transition.post_call_seq,
        pre_state_root: transition.pre_state_root,
        post_state_root: transition.post_state_root,
        pre_lifecycle_root: transition.pre_lifecycle_root,
        post_lifecycle_root: transition.post_lifecycle_root,
        post_street: post.street,
        action_index: witness.pre_overlay.action_index,
        opening_root: witness.pre_overlay.opening_root,
        pre_overlay_root: transition.pre_overlay_root,
        post_overlay_root: transition.post_overlay_root,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    if post_overlay.action_index != public.action_index + 1 {
        return Err("overlay action did not advance exactly once".into());
    }
    public.nullifier = overlay_nullifier(&public)?;
    Ok(public)
}

pub fn derive_call_round_advance_overlay_public_inputs(
    witness: &CallRoundAdvanceWitness,
) -> Result<CallRoundAdvanceOverlayPublicInputs, String> {
    let (post, _, _, post_overlay, _, _) = derive_call_round(witness, true)?;
    let transition = &witness.async_transition;
    let mut public = CallRoundAdvanceOverlayPublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: call_round_advance_overlay_circuit_id(),
        manifest_digest: transition.manifest_digest,
        table_id: transition.table_id,
        hand_id: transition.hand_id,
        pre_call_seq: transition.pre_call_seq,
        post_call_seq: transition.post_call_seq,
        pre_state_root: transition.pre_state_root,
        post_state_root: transition.post_state_root,
        pre_lifecycle_root: transition.pre_lifecycle_root,
        post_lifecycle_root: transition.post_lifecycle_root,
        post_street: post.street,
        action_index: witness.pre_overlay.action_index,
        opening_root: witness.pre_overlay.opening_root,
        pre_overlay_root: transition.pre_overlay_root,
        post_overlay_root: transition.post_overlay_root,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    if post_overlay.action_index != public.action_index + 1 {
        return Err("call overlay action did not advance exactly once".into());
    }
    public.nullifier = call_overlay_nullifier(&public)?;
    Ok(public)
}

pub fn derive_check_round_advance_public_inputs(
    witness: &RoundAdvanceWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<CheckRoundAdvancePublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0) || fee_config_hash == NativeField::from_u64(0) {
        return Err("round deployment identity is zero".into());
    }
    if witness.async_transition.manifest_digest != manifest_digest {
        return Err("round manifest differs from transition".into());
    }
    let (post, _, collected, _) = derive_round(witness, true)?;
    let overlay = derive_round_advance_overlay_public_inputs(witness)?;
    let transition = &witness.async_transition;
    let actor = &witness.seats[usize::from(witness.pre_global.current_turn)];
    let mut public = CheckRoundAdvancePublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: transition.circuit_id,
        manifest_digest,
        table_id: transition.table_id,
        hand_id: transition.hand_id,
        pre_call_seq: transition.pre_call_seq,
        post_call_seq: transition.post_call_seq,
        pre_state_root: transition.pre_state_root,
        post_state_root: transition.post_state_root,
        pre_lifecycle_root: transition.pre_lifecycle_root,
        post_lifecycle_root: transition.post_lifecycle_root,
        rules_root: witness.pre_global.rules_root,
        fee_config_hash,
        actor_seat: witness.pre_global.current_turn,
        actor: actor.address_commitment,
        post_street: post.street,
        collected_bets: collected,
        overlay_action: overlay.action_index,
        overlay_opening_root: overlay.opening_root,
        pre_overlay_root: overlay.pre_overlay_root,
        post_overlay_root: overlay.post_overlay_root,
        overlay_nullifier: overlay.nullifier,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    public.nullifier = parent_nullifier(&public)?;
    if public.nullifier == public.overlay_nullifier {
        return Err("parent and overlay nullifiers collide".into());
    }
    Ok(public)
}

pub fn derive_call_round_advance_public_inputs(
    witness: &CallRoundAdvanceWitness,
    manifest_digest: NativeField,
    fee_config_hash: NativeField,
) -> Result<CallRoundAdvancePublicInputs, String> {
    if manifest_digest == NativeField::from_u64(0) || fee_config_hash == NativeField::from_u64(0) {
        return Err("call round deployment identity is zero".into());
    }
    if witness.async_transition.manifest_digest != manifest_digest {
        return Err("call round manifest differs from transition".into());
    }
    let (post, _, collected, _, call_amount, _) = derive_call_round(witness, true)?;
    let overlay = derive_call_round_advance_overlay_public_inputs(witness)?;
    let transition = &witness.async_transition;
    let actor = &witness.seats[usize::from(witness.pre_global.current_turn)];
    let mut public = CallRoundAdvancePublicInputs {
        protocol_version: PROTOCOL_VERSION,
        circuit_id: transition.circuit_id,
        manifest_digest,
        table_id: transition.table_id,
        hand_id: transition.hand_id,
        pre_call_seq: transition.pre_call_seq,
        post_call_seq: transition.post_call_seq,
        pre_state_root: transition.pre_state_root,
        post_state_root: transition.post_state_root,
        pre_lifecycle_root: transition.pre_lifecycle_root,
        post_lifecycle_root: transition.post_lifecycle_root,
        rules_root: witness.pre_global.rules_root,
        fee_config_hash,
        actor_seat: witness.pre_global.current_turn,
        actor: actor.address_commitment,
        call_amount,
        post_street: post.street,
        collected_bets: collected,
        overlay_action: overlay.action_index,
        overlay_opening_root: overlay.opening_root,
        pre_overlay_root: overlay.pre_overlay_root,
        post_overlay_root: overlay.post_overlay_root,
        overlay_nullifier: overlay.nullifier,
        timeout_blocks: transition.timeout_blocks,
        transition_commitment: transition.digest()?,
        nullifier: NativeField::from_u64(0),
    };
    public.nullifier = call_parent_nullifier(&public)?;
    if public.nullifier == public.overlay_nullifier {
        return Err("call parent and overlay nullifiers collide".into());
    }
    Ok(public)
}

pub fn validate_round_advance_overlay_native(
    public: &RoundAdvanceOverlayPublicInputs,
    witness: &RoundAdvanceWitness,
) -> Result<(), String> {
    let expected = derive_round_advance_overlay_public_inputs(witness)?;
    if public != &expected || public.nullifier == NativeField::from_u64(0) {
        return Err("round overlay statement differs from its openings".into());
    }
    Ok(())
}

pub fn validate_call_round_advance_overlay_native(
    public: &CallRoundAdvanceOverlayPublicInputs,
    witness: &CallRoundAdvanceWitness,
) -> Result<(), String> {
    let expected = derive_call_round_advance_overlay_public_inputs(witness)?;
    if public != &expected || public.nullifier == NativeField::from_u64(0) {
        return Err("call round overlay statement differs from its openings".into());
    }
    Ok(())
}

const P_PROTOCOL: usize = 0;
const P_CIRCUIT: usize = 1;
const P_MANIFEST: usize = 2;
const P_TABLE: usize = 3;
const P_HAND: usize = 4;
const P_PRE_SEQ: usize = 5;
const P_POST_SEQ: usize = 6;
const P_PRE_STATE: usize = 7;
const P_POST_STATE: usize = 8;
const P_PRE_LIFECYCLE: usize = 9;
const P_POST_LIFECYCLE: usize = 10;
const P_RULES: usize = 11;
const P_FEE: usize = 12;
const P_ACTOR_SEAT: usize = 13;
const P_ACTOR: usize = 14;
const P_POST_STREET: usize = 15;
const P_COLLECTED: usize = 16;
const P_OVERLAY_ACTION: usize = 17;
const P_OVERLAY_OPENING: usize = 18;
const P_PRE_OVERLAY: usize = 19;
const P_POST_OVERLAY: usize = 20;
const P_OVERLAY_NULLIFIER: usize = 21;
const P_TIMEOUT: usize = 22;
const P_TRANSITION: usize = 23;
const P_NULLIFIER: usize = 24;

const C_PROTOCOL: usize = 0;
const C_CIRCUIT: usize = 1;
const C_MANIFEST: usize = 2;
const C_TABLE: usize = 3;
const C_HAND: usize = 4;
const C_PRE_SEQ: usize = 5;
const C_POST_SEQ: usize = 6;
const C_PRE_STATE: usize = 7;
const C_POST_STATE: usize = 8;
const C_PRE_LIFECYCLE: usize = 9;
const C_POST_LIFECYCLE: usize = 10;
const C_RULES: usize = 11;
const C_FEE: usize = 12;
const C_ACTOR_SEAT: usize = 13;
const C_ACTOR: usize = 14;
const C_CALL_AMOUNT: usize = 15;
const C_POST_STREET: usize = 16;
const C_COLLECTED: usize = 17;
const C_OVERLAY_ACTION: usize = 18;
const C_OVERLAY_OPENING: usize = 19;
const C_PRE_OVERLAY: usize = 20;
const C_POST_OVERLAY: usize = 21;
const C_OVERLAY_NULLIFIER: usize = 22;
const C_TIMEOUT: usize = 23;
const C_TRANSITION: usize = 24;
const C_NULLIFIER: usize = 25;

const O_PROTOCOL: usize = 0;
const O_CIRCUIT: usize = 1;
const O_MANIFEST: usize = 2;
const O_TABLE: usize = 3;
const O_HAND: usize = 4;
const O_PRE_SEQ: usize = 5;
const O_POST_SEQ: usize = 6;
const O_PRE_STATE: usize = 7;
const O_POST_STATE: usize = 8;
const O_PRE_LIFECYCLE: usize = 9;
const O_POST_LIFECYCLE: usize = 10;
const O_POST_STREET: usize = 11;
const O_ACTION: usize = 12;
const O_OPENING: usize = 13;
const O_PRE_OVERLAY: usize = 14;
const O_POST_OVERLAY: usize = 15;
const O_TIMEOUT: usize = 16;
const O_TRANSITION: usize = 17;
const O_NULLIFIER: usize = 18;

fn overlay_root_circuit(
    opening_root: CircuitField,
    economic_state_root: CircuitField,
    table_id: CircuitField,
    hand_id: CircuitField,
    action_index: CircuitField,
    phase: CircuitField,
    participant_mask: CircuitField,
    shuffle_mask: CircuitField,
    deck_lineage_root: CircuitField,
    reveal_schedule_root: CircuitField,
) -> CircuitField {
    E::hash_psd8(&[
        domain(ROUND_OVERLAY_STATE_DOMAIN),
        opening_root,
        economic_state_root,
        table_id,
        hand_id,
        action_index,
        phase,
        participant_mask,
        shuffle_mask,
        deck_lineage_root,
        reveal_schedule_root,
    ])
}

fn schedule_root_circuit(
    table_id: CircuitField,
    hand_id: CircuitField,
    participant_mask: CircuitField,
    opening_root: CircuitField,
    lineage: CircuitField,
) -> CircuitField {
    E::hash_psd8(&[
        domain(ROUND_DEAL_SCHEDULE_DOMAIN),
        table_id,
        hand_id,
        participant_mask,
        opening_root,
        lineage,
    ])
}

fn mask_count(mask: &U16<E>) -> CircuitField {
    mask.to_bits_le()
        .iter()
        .take(MAX_SEATS)
        .fold(CircuitField::zero(), |sum, bit| {
            sum + CircuitField::from_boolean(bit)
        })
}

struct CircuitRound {
    table_id: CircuitField,
    hand_id: CircuitField,
    pre_seq: CircuitField,
    post_seq: CircuitField,
    pre_state: CircuitField,
    post_state: CircuitField,
    pre_lifecycle: CircuitField,
    post_lifecycle: CircuitField,
    rules_root: CircuitField,
    actor_seat: CircuitField,
    actor: CircuitField,
    action_amount: CircuitField,
    post_street: CircuitField,
    collected: CircuitField,
    overlay_action: CircuitField,
    overlay_opening: CircuitField,
    pre_overlay: CircuitField,
    post_overlay: CircuitField,
    timeout: CircuitField,
    transition: CircuitField,
    transition_manifest: CircuitField,
}

fn emit_round_constraints(witness: &RoundAdvanceWitness) -> CircuitRound {
    let pre = inject_global(&witness.pre_global);
    constrain_global(&pre);
    let actor = pre.current_turn.clone();
    let actor_active = select_mask_bit(&pre.active_mask, &actor);
    let actor_matched = select_mask_bit(&pre.matched_mask, &actor);
    let actor_acted = select_mask_bit(&pre.acted_mask, &actor);
    assert_true(&actor_active);
    assert_true(&actor_matched);
    assert_true(&actor_acted.not());
    assert_true(&constant(1).is_less_than(&mask_count(&pre.live_mask)));

    let rules = inject_rules(&witness.rules);
    constrain_rules(&rules);
    let rules_root = hash_rules(&rules);
    assert_eq(rules_root.clone(), pre.rules_root.clone());
    assert_eq(rules.table_id.clone(), pre.table_id.clone());
    assert_eq(rules.max_players.to_field(), pre.seat_capacity.to_field());

    let pre_seats = inject_seats(&witness.seats);
    let occupied_bits = pre.occupied_mask.to_bits_le();
    let live_bits = pre.live_mask.to_bits_le();
    let active_bits = pre.active_mask.to_bits_le();
    let matched_bits = pre.matched_mask.to_bits_le();
    let acted_bits = pre.acted_mask.to_bits_le();
    let mut collected = U64::<E>::zero();
    let mut post_seats = Vec::with_capacity(MAX_SEATS);
    let mut pre_bets = Vec::with_capacity(MAX_SEATS);
    let mut post_bets = Vec::with_capacity(MAX_SEATS);
    let mut actor_commitment = CircuitField::zero();
    for (index, seat) in pre_seats.iter().enumerate() {
        let index_value = u8_constant(index as u8);
        let in_capacity = index_value.is_less_than(&pre.seat_capacity);
        let is_actor = actor.is_equal(&index_value);
        assert_eq(
            CircuitField::from_boolean(&seat.occupied),
            CircuitField::from_boolean(&occupied_bits[index]),
        );
        let expected_live = &seat.occupied & &seat.folded.clone().not();
        assert_eq(
            CircuitField::from_boolean(&expected_live),
            CircuitField::from_boolean(&live_bits[index]),
        );
        let expected_active =
            &expected_live & &seat.all_in.clone().not() & &seat.status.is_equal(&u8_constant(2));
        assert_eq(
            CircuitField::from_boolean(&expected_active),
            CircuitField::from_boolean(&active_bits[index]),
        );
        let expected_matched = &expected_active & &seat.bet.is_equal(&pre.current_bet);
        assert_eq(
            CircuitField::from_boolean(&expected_matched),
            CircuitField::from_boolean(&matched_bits[index]),
        );
        let done = acted_bits[index].clone() | is_actor.clone();
        assert_equal_when(
            &active_bits[index],
            CircuitField::from_boolean(&done),
            CircuitField::one(),
        );
        assert_equal_when(
            &active_bits[index],
            seat.bet.to_field(),
            pre.current_bet.to_field(),
        );
        let unoccupied = &in_capacity & &seat.occupied.clone().not();
        for value in [
            seat.address_commitment.clone(),
            seat.key_commitment.clone(),
            seat.stack.to_field(),
            seat.bet.to_field(),
            seat.total_bet.to_field(),
            seat.pending_addon.to_field(),
            seat.status.to_field(),
            CircuitField::from_boolean(&seat.folded),
            CircuitField::from_boolean(&seat.all_in),
        ] {
            assert_equal_when(&unoccupied, value, CircuitField::zero());
        }
        actor_commitment += CircuitField::from_boolean(&is_actor) * seat.address_commitment.clone();
        collected = collected.add_checked(&seat.bet);
        pre_bets.push(seat.bet.clone());
        post_bets.push(U64::zero());
        post_seats.push(crate::incremental_state::CircuitSeat {
            address_commitment: seat.address_commitment.clone(),
            key_commitment: seat.key_commitment.clone(),
            stack: seat.stack.clone(),
            bet: U64::zero(),
            total_bet: seat.total_bet.clone(),
            pending_addon: seat.pending_addon.clone(),
            status: seat.status.clone(),
            folded: seat.folded.clone(),
            all_in: seat.all_in.clone(),
            occupied: seat.occupied.clone(),
        });
    }

    let street2 = pre.street.is_equal(&u8_constant(2));
    let street3 = pre.street.is_equal(&u8_constant(3));
    let street4 = pre.street.is_equal(&u8_constant(4));
    assert_true(&(&street2 | &street3 | &street4));
    let post_street = U8::ternary(
        &street2,
        &u8_constant(3),
        &U8::ternary(&street3, &u8_constant(4), &u8_constant(5)),
    );
    let actionable = mask_count(&pre.active_mask);
    let activate_rit = rules.rit_mode.is_equal(&u8_constant(1))
        & pre.runout_count.is_equal(&u8_constant(1))
        & pre.community_cards_count.is_less_than(&u8_constant(5))
        & actionable.is_less_than_or_equal(&constant(1));
    let post_runout = U8::ternary(&activate_rit, &u8_constant(2), &pre.runout_count);
    let post_shared = U8::ternary(
        &activate_rit,
        &pre.community_cards_count,
        &pre.shared_prefix_len,
    );
    let pre_two = CircuitField::from_boolean(&pre.runout_count.is_equal(&u8_constant(2)));
    let expected_pre_cards = mask_count(&pre.dealt_mask) * constant(2)
        + pre.community_cards_count.to_field()
        + pre_two * (pre.second_board_cards_count.to_field() - pre.shared_prefix_len.to_field());
    assert_eq(pre.cards_dealt.to_field(), expected_pre_cards);
    let reveal_cards = CircuitField::from_boolean(&street2) * constant(3)
        + CircuitField::from_boolean(&street3)
        + CircuitField::from_boolean(&street4);
    let reveal_cards_u8 = U8::<E>::from_field(reveal_cards.clone());
    let post_community = pre.community_cards_count.add_checked(&reveal_cards_u8);
    let existing_rit = pre.runout_count.is_equal(&u8_constant(2));
    let post_second = U8::ternary(
        &activate_rit,
        &pre.community_cards_count.add_checked(&reveal_cards_u8),
        &U8::ternary(
            &existing_rit,
            &pre.second_board_cards_count.add_checked(&reveal_cards_u8),
            &U8::zero(),
        ),
    );
    let post_cards =
        U8::<E>::from_field(pre.cards_dealt.to_field() + reveal_cards * post_runout.to_field());
    let mut post_acted_bits = pre.acted_mask.to_bits_le();
    for (index, bit) in post_acted_bits.iter_mut().take(MAX_SEATS).enumerate() {
        *bit |= actor.is_equal(&u8_constant(index as u8));
    }
    let post = CircuitBettingGlobal {
        table_id: pre.table_id.clone(),
        rules_root: pre.rules_root.clone(),
        hand_id: pre.hand_id.clone(),
        call_seq: pre.call_seq.add_checked(&U32::one()),
        street: post_street.clone(),
        current_turn: u8_constant(u8::MAX),
        seat_capacity: pre.seat_capacity.clone(),
        button: pre.button.clone(),
        acted_mask: U16::from_bits_le(&post_acted_bits),
        occupied_mask: pre.occupied_mask.clone(),
        live_mask: pre.live_mask.clone(),
        active_mask: pre.active_mask.clone(),
        matched_mask: pre.matched_mask.clone(),
        dealt_mask: pre.dealt_mask.clone(),
        deck_contributor_mask: pre.deck_contributor_mask.clone(),
        current_bet: U64::zero(),
        min_raise: U64::zero(),
        pot: pre.pot.add_checked(&collected),
        chip_pool: pre.chip_pool.clone(),
        reveal_phase: post_street,
        community_cards_count: post_community,
        cards_dealt: post_cards,
        runout_count: post_runout,
        shared_prefix_len: post_shared,
        second_board_cards_count: post_second,
        other_global_root: pre.other_global_root.clone(),
    };
    constrain_reveal_global(&post);

    let pre_state = compose_state_root(
        hash_global(&pre),
        compute_full_seat_root(&pre_seats, &pre.seat_capacity),
        hash_bet_vector(&pre.seat_capacity, &pre_bets),
    );
    let post_state = compose_state_root(
        hash_global(&post),
        compute_full_seat_root(&post_seats, &post.seat_capacity),
        hash_bet_vector(&post.seat_capacity, &post_bets),
    );

    let pre_lifecycle_value = inject_lifecycle(&witness.pre_lifecycle);
    assert_eq(pre_lifecycle_value.table_id.clone(), pre.table_id.clone());
    assert_eq(
        pre_lifecycle_value.hand_id.to_field(),
        pre.hand_id.to_field(),
    );
    assert_eq(
        pre_lifecycle_value.call_seq.to_field(),
        pre.call_seq.to_field(),
    );
    assert_eq(pre_lifecycle_value.street.to_field(), pre.street.to_field());
    assert_eq(
        pre_lifecycle_value.current_turn.to_field(),
        pre.current_turn.to_field(),
    );
    assert_eq(
        pre_lifecycle_value.deadline_subject.to_field(),
        pre.current_turn.to_field(),
    );
    assert_eq(
        pre_lifecycle_value.timeout_blocks.to_field(),
        rules.betting_timeout_blocks.to_field(),
    );
    assert_true(
        &pre_lifecycle_value
            .time_bank_root
            .is_not_equal(&CircuitField::zero()),
    );
    let post_lifecycle_value = inject_reveal_lifecycle(&witness.post_lifecycle);

    let opening = CircuitField::new(Mode::Private, witness.pre_overlay.opening_root);
    let pre_overlay_economic =
        CircuitField::new(Mode::Private, witness.pre_overlay.economic_state_root);
    let overlay_table = CircuitField::new(Mode::Private, witness.pre_overlay.table_id);
    let overlay_hand = U32::<E>::new(Mode::Private, ConsoleU32::new(witness.pre_overlay.hand_id));
    let overlay_action = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.action_index),
    );
    let overlay_phase = U8::<E>::new(Mode::Private, ConsoleU8::new(witness.pre_overlay.phase));
    let participants = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.participant_mask),
    );
    let shuffle = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.shuffle_mask),
    );
    let lineage = CircuitField::new(Mode::Private, witness.pre_overlay.deck_lineage_root);
    let schedule = CircuitField::new(Mode::Private, witness.pre_overlay.reveal_schedule_root);
    for value in [
        opening.clone(),
        pre_overlay_economic.clone(),
        overlay_table.clone(),
        lineage.clone(),
        schedule.clone(),
    ] {
        assert_true(&value.is_not_equal(&CircuitField::zero()));
    }
    let phase_valid =
        overlay_phase.is_equal(&u8_constant(1)) | overlay_phase.is_equal(&u8_constant(2));
    assert_true(&phase_valid);
    assert_eq(overlay_table.clone(), pre.table_id.clone());
    assert_eq(overlay_hand.to_field(), pre.hand_id.to_field());
    assert_eq(
        participants.to_field(),
        pre.deck_contributor_mask.to_field(),
    );
    assert_eq(shuffle.to_field(), participants.to_field());
    assert_true(&constant(1).is_less_than(&mask_count(&participants)));
    assert_eq(
        schedule.clone(),
        schedule_root_circuit(
            post.table_id.clone(),
            post.hand_id.to_field(),
            post.deck_contributor_mask.to_field(),
            opening.clone(),
            lineage.clone(),
        ),
    );
    let pre_overlay = overlay_root_circuit(
        opening.clone(),
        pre_state.clone(),
        overlay_table.clone(),
        overlay_hand.to_field(),
        overlay_action.to_field(),
        overlay_phase.to_field(),
        participants.to_field(),
        shuffle.to_field(),
        lineage.clone(),
        schedule.clone(),
    );
    let post_action = overlay_action.add_checked(&U16::one());
    let post_overlay = overlay_root_circuit(
        opening.clone(),
        post_state.clone(),
        overlay_table,
        overlay_hand.to_field(),
        post_action.to_field(),
        u8_constant(2).to_field(),
        participants.to_field(),
        shuffle.to_field(),
        lineage,
        schedule,
    );

    assert_eq(post_lifecycle_value.table_id.clone(), post.table_id.clone());
    assert_eq(
        post_lifecycle_value.hand_id.to_field(),
        post.hand_id.to_field(),
    );
    assert_eq(
        post_lifecycle_value.call_seq.to_field(),
        post.call_seq.to_field(),
    );
    assert_eq(
        post_lifecycle_value.phase.to_field(),
        post.street.to_field(),
    );
    assert_eq(
        post_lifecycle_value.action_index.to_field(),
        post_action.to_field(),
    );
    assert_eq(
        post_lifecycle_value.timeout_blocks.to_field(),
        rules.reveal_timeout_blocks.to_field(),
    );
    assert_eq(
        post_lifecycle_value.overlay_root.clone(),
        post_overlay.clone(),
    );

    let transition_value = inject_async_transition(&witness.async_transition);
    for (actual, expected) in [
        (transition_value.table_id.clone(), pre.table_id.clone()),
        (transition_value.hand_id.to_field(), pre.hand_id.to_field()),
        (
            transition_value.pre_call_seq.to_field(),
            pre.call_seq.to_field(),
        ),
        (
            transition_value.post_call_seq.to_field(),
            post.call_seq.to_field(),
        ),
        (transition_value.pre_state_root.clone(), pre_state.clone()),
        (transition_value.post_state_root.clone(), post_state.clone()),
        (
            transition_value.pre_lifecycle_root.clone(),
            hash_lifecycle(&pre_lifecycle_value),
        ),
        (
            transition_value.post_lifecycle_root.clone(),
            hash_reveal_lifecycle(&post_lifecycle_value),
        ),
        (
            transition_value.pre_overlay_root.clone(),
            pre_overlay.clone(),
        ),
        (
            transition_value.post_overlay_root.clone(),
            post_overlay.clone(),
        ),
        (
            transition_value.timeout_blocks.to_field(),
            rules.reveal_timeout_blocks.to_field(),
        ),
        (
            transition_value.circuit_id.clone(),
            domain(CHECK_ROUND_ADVANCE_CIRCUIT_ID_DOMAIN),
        ),
    ] {
        assert_eq(actual, expected);
    }

    CircuitRound {
        table_id: pre.table_id.clone(),
        hand_id: pre.hand_id.to_field(),
        pre_seq: pre.call_seq.to_field(),
        post_seq: post.call_seq.to_field(),
        pre_state,
        post_state,
        pre_lifecycle: hash_lifecycle(&pre_lifecycle_value),
        post_lifecycle: hash_reveal_lifecycle(&post_lifecycle_value),
        rules_root,
        actor_seat: actor.to_field(),
        actor: actor_commitment,
        action_amount: CircuitField::zero(),
        post_street: post.street.to_field(),
        collected: collected.to_field(),
        overlay_action: overlay_action.to_field(),
        overlay_opening: opening,
        pre_overlay,
        post_overlay,
        timeout: rules.reveal_timeout_blocks.to_field(),
        transition: hash_async_transition_circuit(&transition_value),
        transition_manifest: transition_value.manifest_digest,
    }
}

fn emit_call_round_constraints(witness: &CallRoundAdvanceWitness) -> CircuitRound {
    let pre = inject_global(&witness.pre_global);
    constrain_global(&pre);
    let actor = pre.current_turn.clone();
    let actor_active = select_mask_bit(&pre.active_mask, &actor);
    let actor_matched = select_mask_bit(&pre.matched_mask, &actor);
    let actor_acted = select_mask_bit(&pre.acted_mask, &actor);
    assert_true(&actor_active);
    assert_true(&actor_matched.not());
    assert_true(&actor_acted.not());
    assert_true(&constant(1).is_less_than(&mask_count(&pre.live_mask)));

    let rules = inject_rules(&witness.rules);
    constrain_rules(&rules);
    let rules_root = hash_rules(&rules);
    assert_eq(rules_root.clone(), pre.rules_root.clone());
    assert_eq(rules.table_id.clone(), pre.table_id.clone());
    assert_eq(rules.max_players.to_field(), pre.seat_capacity.to_field());

    let pre_seats = inject_seats(&witness.seats);
    let occupied_bits = pre.occupied_mask.to_bits_le();
    let live_bits = pre.live_mask.to_bits_le();
    let active_bits = pre.active_mask.to_bits_le();
    let matched_bits = pre.matched_mask.to_bits_le();
    let acted_bits = pre.acted_mask.to_bits_le();
    let mut collected = U64::<E>::zero();
    let mut post_seats = Vec::with_capacity(MAX_SEATS);
    let mut pre_bets = Vec::with_capacity(MAX_SEATS);
    let mut post_bets = Vec::with_capacity(MAX_SEATS);
    let mut actor_commitment = CircuitField::zero();
    let mut call_amount = CircuitField::zero();
    let mut post_active_bits = active_bits.clone();
    let mut post_matched_bits = matched_bits.clone();
    for (index, seat) in pre_seats.iter().enumerate() {
        let index_value = u8_constant(index as u8);
        let in_capacity = index_value.is_less_than(&pre.seat_capacity);
        let is_actor = actor.is_equal(&index_value);
        assert_eq(
            CircuitField::from_boolean(&seat.occupied),
            CircuitField::from_boolean(&occupied_bits[index]),
        );
        let expected_live = &seat.occupied & &seat.folded.clone().not();
        assert_eq(
            CircuitField::from_boolean(&expected_live),
            CircuitField::from_boolean(&live_bits[index]),
        );
        let expected_active =
            &expected_live & &seat.all_in.clone().not() & &seat.status.is_equal(&u8_constant(2));
        assert_eq(
            CircuitField::from_boolean(&expected_active),
            CircuitField::from_boolean(&active_bits[index]),
        );
        let expected_matched = &expected_active & &seat.bet.is_equal(&pre.current_bet);
        assert_eq(
            CircuitField::from_boolean(&expected_matched),
            CircuitField::from_boolean(&matched_bits[index]),
        );
        let done = acted_bits[index].clone() | is_actor.clone();
        assert_equal_when(
            &active_bits[index],
            CircuitField::from_boolean(&done),
            CircuitField::one(),
        );
        let active_non_actor = &active_bits[index] & &is_actor.clone().not();
        assert_equal_when(
            &active_non_actor,
            seat.bet.to_field(),
            pre.current_bet.to_field(),
        );
        let unoccupied = &in_capacity & &seat.occupied.clone().not();
        for value in [
            seat.address_commitment.clone(),
            seat.key_commitment.clone(),
            seat.stack.to_field(),
            seat.bet.to_field(),
            seat.total_bet.to_field(),
            seat.pending_addon.to_field(),
            seat.status.to_field(),
            CircuitField::from_boolean(&seat.folded),
            CircuitField::from_boolean(&seat.all_in),
        ] {
            assert_equal_when(&unoccupied, value, CircuitField::zero());
        }
        actor_commitment += CircuitField::from_boolean(&is_actor) * seat.address_commitment.clone();
        let actor_current_bet = U64::ternary(&is_actor, &pre.current_bet, &seat.bet);
        let owed = actor_current_bet.sub_checked(&seat.bet);
        let expected_amount = U64::ternary(&seat.stack.is_less_than(&owed), &seat.stack, &owed);
        let actor_amount = U64::ternary(&is_actor, &expected_amount, &U64::zero());
        call_amount += actor_amount.to_field();
        let action_stack = seat.stack.sub_checked(&actor_amount);
        let action_bet = seat.bet.add_checked(&actor_amount);
        let action_total_bet = seat.total_bet.add_checked(&actor_amount);
        let actor_all_in = action_stack.is_zero();
        let action_all_in = Boolean::ternary(&is_actor, &actor_all_in, &seat.all_in);
        let action_status = U8::ternary(
            &is_actor,
            &U8::ternary(&actor_all_in, &u8_constant(4), &u8_constant(2)),
            &seat.status,
        );
        assert_equal_when(
            &is_actor,
            CircuitField::from_boolean(&seat.bet.is_less_than(&pre.current_bet)),
            CircuitField::one(),
        );
        assert_equal_when(
            &is_actor,
            CircuitField::from_boolean(&expected_amount.is_greater_than(&U64::zero())),
            CircuitField::one(),
        );
        post_active_bits[index] = Boolean::ternary(
            &is_actor,
            &actor_all_in.clone().not(),
            &post_active_bits[index],
        );
        post_matched_bits[index] = Boolean::ternary(
            &is_actor,
            &actor_all_in.clone().not(),
            &post_matched_bits[index],
        );
        collected = collected.add_checked(&action_bet);
        pre_bets.push(seat.bet.clone());
        post_bets.push(U64::zero());
        post_seats.push(crate::incremental_state::CircuitSeat {
            address_commitment: seat.address_commitment.clone(),
            key_commitment: seat.key_commitment.clone(),
            stack: action_stack,
            bet: U64::zero(),
            total_bet: action_total_bet,
            pending_addon: seat.pending_addon.clone(),
            status: action_status,
            folded: seat.folded.clone(),
            all_in: action_all_in,
            occupied: seat.occupied.clone(),
        });
    }

    let street2 = pre.street.is_equal(&u8_constant(2));
    let street3 = pre.street.is_equal(&u8_constant(3));
    let street4 = pre.street.is_equal(&u8_constant(4));
    assert_true(&(&street2 | &street3 | &street4));
    let post_street = U8::ternary(
        &street2,
        &u8_constant(3),
        &U8::ternary(&street3, &u8_constant(4), &u8_constant(5)),
    );
    let post_active_mask = U16::from_bits_le(&post_active_bits);
    let post_matched_mask = U16::from_bits_le(&post_matched_bits);
    let actionable = mask_count(&post_active_mask);
    let activate_rit = rules.rit_mode.is_equal(&u8_constant(1))
        & pre.runout_count.is_equal(&u8_constant(1))
        & pre.community_cards_count.is_less_than(&u8_constant(5))
        & actionable.is_less_than_or_equal(&constant(1));
    let post_runout = U8::ternary(&activate_rit, &u8_constant(2), &pre.runout_count);
    let post_shared = U8::ternary(
        &activate_rit,
        &pre.community_cards_count,
        &pre.shared_prefix_len,
    );
    let pre_two = CircuitField::from_boolean(&pre.runout_count.is_equal(&u8_constant(2)));
    let expected_pre_cards = mask_count(&pre.dealt_mask) * constant(2)
        + pre.community_cards_count.to_field()
        + pre_two * (pre.second_board_cards_count.to_field() - pre.shared_prefix_len.to_field());
    assert_eq(pre.cards_dealt.to_field(), expected_pre_cards);
    let reveal_cards = CircuitField::from_boolean(&street2) * constant(3)
        + CircuitField::from_boolean(&street3)
        + CircuitField::from_boolean(&street4);
    let reveal_cards_u8 = U8::<E>::from_field(reveal_cards.clone());
    let post_community = pre.community_cards_count.add_checked(&reveal_cards_u8);
    let existing_rit = pre.runout_count.is_equal(&u8_constant(2));
    let post_second = U8::ternary(
        &activate_rit,
        &pre.community_cards_count.add_checked(&reveal_cards_u8),
        &U8::ternary(
            &existing_rit,
            &pre.second_board_cards_count.add_checked(&reveal_cards_u8),
            &U8::zero(),
        ),
    );
    let post_cards =
        U8::<E>::from_field(pre.cards_dealt.to_field() + reveal_cards * post_runout.to_field());
    let mut post_acted_bits = pre.acted_mask.to_bits_le();
    for (index, bit) in post_acted_bits.iter_mut().take(MAX_SEATS).enumerate() {
        *bit |= actor.is_equal(&u8_constant(index as u8));
    }
    let post = CircuitBettingGlobal {
        table_id: pre.table_id.clone(),
        rules_root: pre.rules_root.clone(),
        hand_id: pre.hand_id.clone(),
        call_seq: pre.call_seq.add_checked(&U32::one()),
        street: post_street.clone(),
        current_turn: u8_constant(u8::MAX),
        seat_capacity: pre.seat_capacity.clone(),
        button: pre.button.clone(),
        acted_mask: U16::from_bits_le(&post_acted_bits),
        occupied_mask: pre.occupied_mask.clone(),
        live_mask: pre.live_mask.clone(),
        active_mask: post_active_mask,
        matched_mask: post_matched_mask,
        dealt_mask: pre.dealt_mask.clone(),
        deck_contributor_mask: pre.deck_contributor_mask.clone(),
        current_bet: U64::zero(),
        min_raise: U64::zero(),
        pot: pre.pot.add_checked(&collected),
        chip_pool: pre.chip_pool.clone(),
        reveal_phase: post_street,
        community_cards_count: post_community,
        cards_dealt: post_cards,
        runout_count: post_runout,
        shared_prefix_len: post_shared,
        second_board_cards_count: post_second,
        other_global_root: pre.other_global_root.clone(),
    };
    constrain_reveal_global(&post);

    let pre_state = compose_state_root(
        hash_global(&pre),
        compute_full_seat_root(&pre_seats, &pre.seat_capacity),
        hash_bet_vector(&pre.seat_capacity, &pre_bets),
    );
    let post_state = compose_state_root(
        hash_global(&post),
        compute_full_seat_root(&post_seats, &post.seat_capacity),
        hash_bet_vector(&post.seat_capacity, &post_bets),
    );

    let pre_lifecycle_value = inject_lifecycle(&witness.pre_lifecycle);
    assert_eq(pre_lifecycle_value.table_id.clone(), pre.table_id.clone());
    assert_eq(
        pre_lifecycle_value.hand_id.to_field(),
        pre.hand_id.to_field(),
    );
    assert_eq(
        pre_lifecycle_value.call_seq.to_field(),
        pre.call_seq.to_field(),
    );
    assert_eq(pre_lifecycle_value.street.to_field(), pre.street.to_field());
    assert_eq(
        pre_lifecycle_value.current_turn.to_field(),
        pre.current_turn.to_field(),
    );
    assert_eq(
        pre_lifecycle_value.deadline_subject.to_field(),
        pre.current_turn.to_field(),
    );
    assert_eq(
        pre_lifecycle_value.timeout_blocks.to_field(),
        rules.betting_timeout_blocks.to_field(),
    );
    assert_true(
        &pre_lifecycle_value
            .time_bank_root
            .is_not_equal(&CircuitField::zero()),
    );
    let post_lifecycle_value = inject_reveal_lifecycle(&witness.post_lifecycle);

    let opening = CircuitField::new(Mode::Private, witness.pre_overlay.opening_root);
    let pre_overlay_economic =
        CircuitField::new(Mode::Private, witness.pre_overlay.economic_state_root);
    let overlay_table = CircuitField::new(Mode::Private, witness.pre_overlay.table_id);
    let overlay_hand = U32::<E>::new(Mode::Private, ConsoleU32::new(witness.pre_overlay.hand_id));
    let overlay_action = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.action_index),
    );
    let overlay_phase = U8::<E>::new(Mode::Private, ConsoleU8::new(witness.pre_overlay.phase));
    let participants = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.participant_mask),
    );
    let shuffle = U16::<E>::new(
        Mode::Private,
        ConsoleU16::new(witness.pre_overlay.shuffle_mask),
    );
    let lineage = CircuitField::new(Mode::Private, witness.pre_overlay.deck_lineage_root);
    let schedule = CircuitField::new(Mode::Private, witness.pre_overlay.reveal_schedule_root);
    for value in [
        opening.clone(),
        pre_overlay_economic.clone(),
        overlay_table.clone(),
        lineage.clone(),
        schedule.clone(),
    ] {
        assert_true(&value.is_not_equal(&CircuitField::zero()));
    }
    let phase_valid =
        overlay_phase.is_equal(&u8_constant(1)) | overlay_phase.is_equal(&u8_constant(2));
    assert_true(&phase_valid);
    assert_eq(overlay_table.clone(), pre.table_id.clone());
    assert_eq(overlay_hand.to_field(), pre.hand_id.to_field());
    assert_eq(
        participants.to_field(),
        pre.deck_contributor_mask.to_field(),
    );
    assert_eq(shuffle.to_field(), participants.to_field());
    assert_true(&constant(1).is_less_than(&mask_count(&participants)));
    assert_eq(
        schedule.clone(),
        schedule_root_circuit(
            post.table_id.clone(),
            post.hand_id.to_field(),
            post.deck_contributor_mask.to_field(),
            opening.clone(),
            lineage.clone(),
        ),
    );
    let pre_overlay = overlay_root_circuit(
        opening.clone(),
        pre_state.clone(),
        overlay_table.clone(),
        overlay_hand.to_field(),
        overlay_action.to_field(),
        overlay_phase.to_field(),
        participants.to_field(),
        shuffle.to_field(),
        lineage.clone(),
        schedule.clone(),
    );
    let post_action = overlay_action.add_checked(&U16::one());
    let post_overlay = overlay_root_circuit(
        opening.clone(),
        post_state.clone(),
        overlay_table,
        overlay_hand.to_field(),
        post_action.to_field(),
        u8_constant(2).to_field(),
        participants.to_field(),
        shuffle.to_field(),
        lineage,
        schedule,
    );

    assert_eq(post_lifecycle_value.table_id.clone(), post.table_id.clone());
    assert_eq(
        post_lifecycle_value.hand_id.to_field(),
        post.hand_id.to_field(),
    );
    assert_eq(
        post_lifecycle_value.call_seq.to_field(),
        post.call_seq.to_field(),
    );
    assert_eq(
        post_lifecycle_value.phase.to_field(),
        post.street.to_field(),
    );
    assert_eq(
        post_lifecycle_value.action_index.to_field(),
        post_action.to_field(),
    );
    assert_eq(
        post_lifecycle_value.timeout_blocks.to_field(),
        rules.reveal_timeout_blocks.to_field(),
    );
    assert_eq(
        post_lifecycle_value.overlay_root.clone(),
        post_overlay.clone(),
    );

    let transition_value = inject_async_transition(&witness.async_transition);
    for (actual, expected) in [
        (transition_value.table_id.clone(), pre.table_id.clone()),
        (transition_value.hand_id.to_field(), pre.hand_id.to_field()),
        (
            transition_value.pre_call_seq.to_field(),
            pre.call_seq.to_field(),
        ),
        (
            transition_value.post_call_seq.to_field(),
            post.call_seq.to_field(),
        ),
        (transition_value.pre_state_root.clone(), pre_state.clone()),
        (transition_value.post_state_root.clone(), post_state.clone()),
        (
            transition_value.pre_lifecycle_root.clone(),
            hash_lifecycle(&pre_lifecycle_value),
        ),
        (
            transition_value.post_lifecycle_root.clone(),
            hash_reveal_lifecycle(&post_lifecycle_value),
        ),
        (
            transition_value.pre_overlay_root.clone(),
            pre_overlay.clone(),
        ),
        (
            transition_value.post_overlay_root.clone(),
            post_overlay.clone(),
        ),
        (
            transition_value.timeout_blocks.to_field(),
            rules.reveal_timeout_blocks.to_field(),
        ),
        (
            transition_value.circuit_id.clone(),
            domain(CALL_ROUND_ADVANCE_CIRCUIT_ID_DOMAIN),
        ),
    ] {
        assert_eq(actual, expected);
    }

    CircuitRound {
        table_id: pre.table_id.clone(),
        hand_id: pre.hand_id.to_field(),
        pre_seq: pre.call_seq.to_field(),
        post_seq: post.call_seq.to_field(),
        pre_state,
        post_state,
        pre_lifecycle: hash_lifecycle(&pre_lifecycle_value),
        post_lifecycle: hash_reveal_lifecycle(&post_lifecycle_value),
        rules_root,
        actor_seat: actor.to_field(),
        actor: actor_commitment,
        action_amount: call_amount,
        post_street: post.street.to_field(),
        collected: collected.to_field(),
        overlay_action: overlay_action.to_field(),
        overlay_opening: opening,
        pre_overlay,
        post_overlay,
        timeout: rules.reveal_timeout_blocks.to_field(),
        transition: hash_async_transition_circuit(&transition_value),
        transition_manifest: transition_value.manifest_digest,
    }
}

fn emit_parent_constraints(public: &[CircuitField], witness: &RoundAdvanceWitness) {
    debug_assert_eq!(public.len(), CHECK_ROUND_ADVANCE_PUBLIC_INPUT_COUNT);
    assert_eq(
        public[P_PROTOCOL].clone(),
        constant(u64::from(PROTOCOL_VERSION)),
    );
    assert_eq(
        public[P_CIRCUIT].clone(),
        domain(CHECK_ROUND_ADVANCE_CIRCUIT_ID_DOMAIN),
    );
    for index in [
        P_MANIFEST,
        P_TABLE,
        P_PRE_STATE,
        P_POST_STATE,
        P_PRE_LIFECYCLE,
        P_POST_LIFECYCLE,
        P_RULES,
        P_FEE,
        P_ACTOR,
        P_OVERLAY_OPENING,
        P_PRE_OVERLAY,
        P_POST_OVERLAY,
        P_OVERLAY_NULLIFIER,
        P_TRANSITION,
        P_NULLIFIER,
    ] {
        assert_true(&public[index].is_not_equal(&CircuitField::zero()));
    }
    let round = emit_round_constraints(witness);
    for (actual, expected) in [
        (round.table_id, public[P_TABLE].clone()),
        (round.hand_id, public[P_HAND].clone()),
        (round.pre_seq, public[P_PRE_SEQ].clone()),
        (round.post_seq, public[P_POST_SEQ].clone()),
        (round.pre_state, public[P_PRE_STATE].clone()),
        (round.post_state, public[P_POST_STATE].clone()),
        (round.pre_lifecycle, public[P_PRE_LIFECYCLE].clone()),
        (round.post_lifecycle, public[P_POST_LIFECYCLE].clone()),
        (round.rules_root, public[P_RULES].clone()),
        (round.actor_seat, public[P_ACTOR_SEAT].clone()),
        (round.actor, public[P_ACTOR].clone()),
        (round.post_street, public[P_POST_STREET].clone()),
        (round.collected, public[P_COLLECTED].clone()),
        (round.overlay_action, public[P_OVERLAY_ACTION].clone()),
        (round.overlay_opening, public[P_OVERLAY_OPENING].clone()),
        (round.pre_overlay, public[P_PRE_OVERLAY].clone()),
        (round.post_overlay, public[P_POST_OVERLAY].clone()),
        (round.timeout, public[P_TIMEOUT].clone()),
        (round.transition, public[P_TRANSITION].clone()),
        (round.transition_manifest, public[P_MANIFEST].clone()),
    ] {
        assert_eq(actual, expected);
    }
    let overlay_nullifier = E::hash_psd8(&[
        domain(ROUND_ADVANCE_OVERLAY_NULLIFIER_DOMAIN),
        domain(ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN),
        public[P_MANIFEST].clone(),
        public[P_TABLE].clone(),
        public[P_HAND].clone(),
        public[P_PRE_SEQ].clone(),
        public[P_POST_SEQ].clone(),
        public[P_PRE_STATE].clone(),
        public[P_POST_STATE].clone(),
        public[P_PRE_LIFECYCLE].clone(),
        public[P_POST_LIFECYCLE].clone(),
        public[P_POST_STREET].clone(),
        public[P_OVERLAY_ACTION].clone(),
        public[P_OVERLAY_OPENING].clone(),
        public[P_PRE_OVERLAY].clone(),
        public[P_POST_OVERLAY].clone(),
        public[P_TIMEOUT].clone(),
        public[P_TRANSITION].clone(),
    ]);
    assert_eq(overlay_nullifier, public[P_OVERLAY_NULLIFIER].clone());
    let mut fields = vec![domain(CHECK_ROUND_ADVANCE_NULLIFIER_DOMAIN)];
    fields.extend(public[P_CIRCUIT..P_NULLIFIER].iter().cloned());
    assert_eq(E::hash_psd8(&fields), public[P_NULLIFIER].clone());
    assert_true(&public[P_NULLIFIER].is_not_equal(&public[P_OVERLAY_NULLIFIER]));
}

fn emit_overlay_constraints(public: &[CircuitField], witness: &RoundAdvanceWitness) {
    debug_assert_eq!(public.len(), ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT);
    assert_eq(
        public[O_PROTOCOL].clone(),
        constant(u64::from(PROTOCOL_VERSION)),
    );
    assert_eq(
        public[O_CIRCUIT].clone(),
        domain(ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN),
    );
    for index in [
        O_MANIFEST,
        O_TABLE,
        O_PRE_STATE,
        O_POST_STATE,
        O_PRE_LIFECYCLE,
        O_POST_LIFECYCLE,
        O_OPENING,
        O_PRE_OVERLAY,
        O_POST_OVERLAY,
        O_TRANSITION,
        O_NULLIFIER,
    ] {
        assert_true(&public[index].is_not_equal(&CircuitField::zero()));
    }
    let round = emit_round_constraints(witness);
    for (actual, expected) in [
        (round.table_id, public[O_TABLE].clone()),
        (round.hand_id, public[O_HAND].clone()),
        (round.pre_seq, public[O_PRE_SEQ].clone()),
        (round.post_seq, public[O_POST_SEQ].clone()),
        (round.pre_state, public[O_PRE_STATE].clone()),
        (round.post_state, public[O_POST_STATE].clone()),
        (round.pre_lifecycle, public[O_PRE_LIFECYCLE].clone()),
        (round.post_lifecycle, public[O_POST_LIFECYCLE].clone()),
        (round.post_street, public[O_POST_STREET].clone()),
        (round.overlay_action, public[O_ACTION].clone()),
        (round.overlay_opening, public[O_OPENING].clone()),
        (round.pre_overlay, public[O_PRE_OVERLAY].clone()),
        (round.post_overlay, public[O_POST_OVERLAY].clone()),
        (round.timeout, public[O_TIMEOUT].clone()),
        (round.transition, public[O_TRANSITION].clone()),
        (round.transition_manifest, public[O_MANIFEST].clone()),
    ] {
        assert_eq(actual, expected);
    }
    let mut fields = vec![domain(ROUND_ADVANCE_OVERLAY_NULLIFIER_DOMAIN)];
    fields.extend(public[O_CIRCUIT..O_NULLIFIER].iter().cloned());
    assert_eq(E::hash_psd8(&fields), public[O_NULLIFIER].clone());
}

fn emit_call_parent_constraints(public: &[CircuitField], witness: &CallRoundAdvanceWitness) {
    debug_assert_eq!(public.len(), CALL_ROUND_ADVANCE_PUBLIC_INPUT_COUNT);
    assert_eq(
        public[C_PROTOCOL].clone(),
        constant(u64::from(PROTOCOL_VERSION)),
    );
    assert_eq(
        public[C_CIRCUIT].clone(),
        domain(CALL_ROUND_ADVANCE_CIRCUIT_ID_DOMAIN),
    );
    for index in [
        C_MANIFEST,
        C_TABLE,
        C_PRE_STATE,
        C_POST_STATE,
        C_PRE_LIFECYCLE,
        C_POST_LIFECYCLE,
        C_RULES,
        C_FEE,
        C_ACTOR,
        C_CALL_AMOUNT,
        C_OVERLAY_OPENING,
        C_PRE_OVERLAY,
        C_POST_OVERLAY,
        C_OVERLAY_NULLIFIER,
        C_TRANSITION,
        C_NULLIFIER,
    ] {
        assert_true(&public[index].is_not_equal(&CircuitField::zero()));
    }
    let round = emit_call_round_constraints(witness);
    for (actual, expected) in [
        (round.table_id, public[C_TABLE].clone()),
        (round.hand_id, public[C_HAND].clone()),
        (round.pre_seq, public[C_PRE_SEQ].clone()),
        (round.post_seq, public[C_POST_SEQ].clone()),
        (round.pre_state, public[C_PRE_STATE].clone()),
        (round.post_state, public[C_POST_STATE].clone()),
        (round.pre_lifecycle, public[C_PRE_LIFECYCLE].clone()),
        (round.post_lifecycle, public[C_POST_LIFECYCLE].clone()),
        (round.rules_root, public[C_RULES].clone()),
        (round.actor_seat, public[C_ACTOR_SEAT].clone()),
        (round.actor, public[C_ACTOR].clone()),
        (round.action_amount, public[C_CALL_AMOUNT].clone()),
        (round.post_street, public[C_POST_STREET].clone()),
        (round.collected, public[C_COLLECTED].clone()),
        (round.overlay_action, public[C_OVERLAY_ACTION].clone()),
        (round.overlay_opening, public[C_OVERLAY_OPENING].clone()),
        (round.pre_overlay, public[C_PRE_OVERLAY].clone()),
        (round.post_overlay, public[C_POST_OVERLAY].clone()),
        (round.timeout, public[C_TIMEOUT].clone()),
        (round.transition, public[C_TRANSITION].clone()),
        (round.transition_manifest, public[C_MANIFEST].clone()),
    ] {
        assert_eq(actual, expected);
    }
    let overlay_nullifier = E::hash_psd8(&[
        domain(CALL_ROUND_ADVANCE_OVERLAY_NULLIFIER_DOMAIN),
        domain(CALL_ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN),
        public[C_MANIFEST].clone(),
        public[C_TABLE].clone(),
        public[C_HAND].clone(),
        public[C_PRE_SEQ].clone(),
        public[C_POST_SEQ].clone(),
        public[C_PRE_STATE].clone(),
        public[C_POST_STATE].clone(),
        public[C_PRE_LIFECYCLE].clone(),
        public[C_POST_LIFECYCLE].clone(),
        public[C_POST_STREET].clone(),
        public[C_OVERLAY_ACTION].clone(),
        public[C_OVERLAY_OPENING].clone(),
        public[C_PRE_OVERLAY].clone(),
        public[C_POST_OVERLAY].clone(),
        public[C_TIMEOUT].clone(),
        public[C_TRANSITION].clone(),
    ]);
    assert_eq(overlay_nullifier, public[C_OVERLAY_NULLIFIER].clone());
    let mut fields = vec![domain(CALL_ROUND_ADVANCE_NULLIFIER_DOMAIN)];
    fields.extend(public[C_CIRCUIT..C_NULLIFIER].iter().cloned());
    assert_eq(E::hash_psd8(&fields), public[C_NULLIFIER].clone());
    assert_true(&public[C_NULLIFIER].is_not_equal(&public[C_OVERLAY_NULLIFIER]));
}

fn emit_call_overlay_constraints(public: &[CircuitField], witness: &CallRoundAdvanceWitness) {
    debug_assert_eq!(public.len(), ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT);
    assert_eq(
        public[O_PROTOCOL].clone(),
        constant(u64::from(PROTOCOL_VERSION)),
    );
    assert_eq(
        public[O_CIRCUIT].clone(),
        domain(CALL_ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN),
    );
    for index in [
        O_MANIFEST,
        O_TABLE,
        O_PRE_STATE,
        O_POST_STATE,
        O_PRE_LIFECYCLE,
        O_POST_LIFECYCLE,
        O_OPENING,
        O_PRE_OVERLAY,
        O_POST_OVERLAY,
        O_TRANSITION,
        O_NULLIFIER,
    ] {
        assert_true(&public[index].is_not_equal(&CircuitField::zero()));
    }
    let round = emit_call_round_constraints(witness);
    for (actual, expected) in [
        (round.table_id, public[O_TABLE].clone()),
        (round.hand_id, public[O_HAND].clone()),
        (round.pre_seq, public[O_PRE_SEQ].clone()),
        (round.post_seq, public[O_POST_SEQ].clone()),
        (round.pre_state, public[O_PRE_STATE].clone()),
        (round.post_state, public[O_POST_STATE].clone()),
        (round.pre_lifecycle, public[O_PRE_LIFECYCLE].clone()),
        (round.post_lifecycle, public[O_POST_LIFECYCLE].clone()),
        (round.post_street, public[O_POST_STREET].clone()),
        (round.overlay_action, public[O_ACTION].clone()),
        (round.overlay_opening, public[O_OPENING].clone()),
        (round.pre_overlay, public[O_PRE_OVERLAY].clone()),
        (round.post_overlay, public[O_POST_OVERLAY].clone()),
        (round.timeout, public[O_TIMEOUT].clone()),
        (round.transition, public[O_TRANSITION].clone()),
        (round.transition_manifest, public[O_MANIFEST].clone()),
    ] {
        assert_eq(actual, expected);
    }
    let mut fields = vec![domain(CALL_ROUND_ADVANCE_OVERLAY_NULLIFIER_DOMAIN)];
    fields.extend(public[O_CIRCUIT..O_NULLIFIER].iter().cloned());
    assert_eq(E::hash_psd8(&fields), public[O_NULLIFIER].clone());
}

pub fn evaluate_check_round_advance_assignment(
    inputs: &CheckRoundAdvancePublicInputs,
    witness: &RoundAdvanceWitness,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    E::initialize_global_constants();
    let public = inputs
        .to_console_fields()
        .into_iter()
        .map(|value| CircuitField::new(Mode::Public, value))
        .collect::<Vec<_>>();
    emit_parent_constraints(&public, witness);
    let satisfied = E::is_satisfied();
    let assignment = E::eject_assignment_and_reset();
    (satisfied, assignment)
}

pub fn evaluate_round_advance_overlay_assignment(
    inputs: &RoundAdvanceOverlayPublicInputs,
    witness: &RoundAdvanceWitness,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    E::initialize_global_constants();
    let public = inputs
        .to_console_fields()
        .into_iter()
        .map(|value| CircuitField::new(Mode::Public, value))
        .collect::<Vec<_>>();
    emit_overlay_constraints(&public, witness);
    let satisfied = E::is_satisfied();
    let assignment = E::eject_assignment_and_reset();
    (satisfied, assignment)
}

pub fn evaluate_call_round_advance_assignment(
    inputs: &CallRoundAdvancePublicInputs,
    witness: &CallRoundAdvanceWitness,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    E::initialize_global_constants();
    let public = inputs
        .to_console_fields()
        .into_iter()
        .map(|value| CircuitField::new(Mode::Public, value))
        .collect::<Vec<_>>();
    emit_call_parent_constraints(&public, witness);
    let satisfied = E::is_satisfied();
    let assignment = E::eject_assignment_and_reset();
    (satisfied, assignment)
}

pub fn evaluate_call_round_advance_overlay_assignment(
    inputs: &CallRoundAdvanceOverlayPublicInputs,
    witness: &CallRoundAdvanceWitness,
) -> (bool, Assignment<<E as Environment>::BaseField>) {
    E::initialize_global_constants();
    let public = inputs
        .to_console_fields()
        .into_iter()
        .map(|value| CircuitField::new(Mode::Public, value))
        .collect::<Vec<_>>();
    emit_call_overlay_constraints(&public, witness);
    let satisfied = E::is_satisfied();
    let assignment = E::eject_assignment_and_reset();
    (satisfied, assignment)
}

pub fn validate_check_round_advance_native(
    public: &CheckRoundAdvancePublicInputs,
    witness: &RoundAdvanceWitness,
) -> Result<(), String> {
    let expected = derive_check_round_advance_public_inputs(
        witness,
        public.manifest_digest,
        public.fee_config_hash,
    )?;
    if public != &expected || public.nullifier == NativeField::from_u64(0) {
        return Err("check round advance statement differs from its openings".into());
    }
    Ok(())
}

pub fn validate_call_round_advance_native(
    public: &CallRoundAdvancePublicInputs,
    witness: &CallRoundAdvanceWitness,
) -> Result<(), String> {
    let expected = derive_call_round_advance_public_inputs(
        witness,
        public.manifest_digest,
        public.fee_config_hash,
    )?;
    if public != &expected || public.nullifier == NativeField::from_u64(0) {
        return Err("call round advance statement differs from its openings".into());
    }
    Ok(())
}

pub fn validate_round_advance_link(
    parent: &CheckRoundAdvancePublicInputs,
    overlay: &RoundAdvanceOverlayPublicInputs,
) -> Result<(), String> {
    if parent.manifest_digest != overlay.manifest_digest
        || parent.table_id != overlay.table_id
        || parent.hand_id != overlay.hand_id
        || parent.pre_call_seq != overlay.pre_call_seq
        || parent.post_call_seq != overlay.post_call_seq
        || parent.pre_state_root != overlay.pre_state_root
        || parent.post_state_root != overlay.post_state_root
        || parent.pre_lifecycle_root != overlay.pre_lifecycle_root
        || parent.post_lifecycle_root != overlay.post_lifecycle_root
        || parent.post_street != overlay.post_street
        || parent.overlay_action != overlay.action_index
        || parent.overlay_opening_root != overlay.opening_root
        || parent.pre_overlay_root != overlay.pre_overlay_root
        || parent.post_overlay_root != overlay.post_overlay_root
        || parent.overlay_nullifier != overlay.nullifier
        || parent.timeout_blocks != overlay.timeout_blocks
        || parent.transition_commitment != overlay.transition_commitment
    {
        return Err("round parent and overlay statements are not exactly linked".into());
    }
    Ok(())
}

pub fn validate_call_round_advance_link(
    parent: &CallRoundAdvancePublicInputs,
    overlay: &CallRoundAdvanceOverlayPublicInputs,
) -> Result<(), String> {
    if parent.manifest_digest != overlay.manifest_digest
        || parent.table_id != overlay.table_id
        || parent.hand_id != overlay.hand_id
        || parent.pre_call_seq != overlay.pre_call_seq
        || parent.post_call_seq != overlay.post_call_seq
        || parent.pre_state_root != overlay.pre_state_root
        || parent.post_state_root != overlay.post_state_root
        || parent.pre_lifecycle_root != overlay.pre_lifecycle_root
        || parent.post_lifecycle_root != overlay.post_lifecycle_root
        || parent.post_street != overlay.post_street
        || parent.overlay_action != overlay.action_index
        || parent.overlay_opening_root != overlay.opening_root
        || parent.pre_overlay_root != overlay.pre_overlay_root
        || parent.post_overlay_root != overlay.post_overlay_root
        || parent.overlay_nullifier != overlay.nullifier
        || parent.timeout_blocks != overlay.timeout_blocks
        || parent.transition_commitment != overlay.transition_commitment
    {
        return Err("call round parent and overlay statements are not exactly linked".into());
    }
    Ok(())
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

    fn fixture(
        activate_rit: bool,
    ) -> (
        CheckRoundAdvancePublicInputs,
        RoundAdvanceOverlayPublicInputs,
        RoundAdvanceWitness,
    ) {
        let table = NativeField::from_u64(if activate_rit { 810 } else { 800 });
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: u8::from(activate_rit),
            other_rules_root: NativeField::from_u64(801),
        };
        let mut seats = [empty_seat(); MAX_SEATS];
        for (index, seat) in seats.iter_mut().take(3).enumerate() {
            let all_in = activate_rit && index != 0;
            *seat = SeatOpening {
                address_commitment: NativeField::from_u64(820 + index as u64),
                key_commitment: NativeField::from_u64(830 + index as u64),
                stack: if all_in { 0 } else { 100 },
                bet: 20,
                total_bet: 20,
                pending_addon: 0,
                status: if all_in { 4 } else { 2 },
                folded: false,
                all_in,
                occupied: true,
            };
        }
        let active_mask = if activate_rit { 0b001 } else { 0b111 };
        let mut pre = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 12,
            call_seq: 30,
            street: 2,
            current_turn: 0,
            seat_capacity: 3,
            button: 2,
            acted_mask: if activate_rit { 0 } else { 0b110 },
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask,
            matched_mask: active_mask,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 20,
            min_raise: 20,
            pot: 100,
            chip_pool: 1000,
            reveal_phase: 0,
            community_cards_count: 0,
            cards_dealt: 6,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(840),
        };
        let pre_lifecycle = BettingLifecycle {
            table_id: table,
            hand_id: pre.hand_id,
            call_seq: pre.call_seq,
            street: pre.street,
            current_turn: pre.current_turn,
            deadline_subject: pre.current_turn,
            timeout_blocks: rules.betting_timeout_blocks,
            time_bank_root: NativeField::from_u64(850),
        };
        let pre_state = compose_state_root_native(
            hash_global_native(&pre).unwrap(),
            compute_full_seat_root_native(&seats, pre.seat_capacity).unwrap(),
            hash_bet_vector_native(pre.seat_capacity, &seats.map(|seat| seat.bet)).unwrap(),
        )
        .unwrap();

        pre.call_seq += 1;
        pre.street = 3;
        pre.current_turn = u8::MAX;
        pre.acted_mask |= 1;
        pre.current_bet = 0;
        pre.min_raise = 0;
        pre.pot += 60;
        pre.reveal_phase = 3;
        pre.community_cards_count = 3;
        if activate_rit {
            pre.cards_dealt = 12;
            pre.runout_count = 2;
            pre.second_board_cards_count = 3;
        } else {
            pre.cards_dealt = 9;
        }
        let post = pre;
        let mut post_seats = seats;
        for seat in post_seats.iter_mut().take(3) {
            seat.bet = 0;
        }
        let post_state = compose_state_root_native(
            hash_reveal_global_native(&post).unwrap(),
            compute_full_seat_root_native(&post_seats, post.seat_capacity).unwrap(),
            hash_bet_vector_native(post.seat_capacity, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        let lineage = NativeField::from_u64(860);
        let pre_overlay = RoundOverlayState {
            opening_root: NativeField::from_u64(861),
            economic_state_root: pre_state,
            table_id: table,
            hand_id: post.hand_id,
            action_index: 7,
            phase: 1,
            participant_mask: 0b111,
            shuffle_mask: 0b111,
            deck_lineage_root: lineage,
            reveal_schedule_root: round_deal_schedule_root_native(
                post.table_id,
                post.hand_id,
                post.deck_contributor_mask,
                NativeField::from_u64(861),
                lineage,
            )
            .unwrap(),
        };
        let pre_overlay_root = pre_overlay.digest(post.seat_capacity).unwrap();
        let post_overlay = RoundOverlayState {
            economic_state_root: post_state,
            action_index: 8,
            phase: 2,
            ..pre_overlay
        };
        let post_overlay_root = post_overlay.digest(post.seat_capacity).unwrap();
        let post_lifecycle = RevealLifecycle {
            table_id: table,
            hand_id: post.hand_id,
            call_seq: post.call_seq,
            phase: post.street,
            action_index: post_overlay.action_index,
            timeout_blocks: rules.reveal_timeout_blocks,
            overlay_root: post_overlay_root,
        };
        let manifest = NativeField::from_u64(870);
        let witness = RoundAdvanceWitness {
            pre_global: BettingGlobal {
                call_seq: post.call_seq - 1,
                street: 2,
                current_turn: 0,
                acted_mask: if activate_rit { 0 } else { 0b110 },
                current_bet: 20,
                min_raise: 20,
                pot: 100,
                reveal_phase: 0,
                community_cards_count: 0,
                cards_dealt: 6,
                runout_count: 1,
                shared_prefix_len: 0,
                second_board_cards_count: 0,
                ..post
            },
            seats,
            pre_lifecycle,
            post_lifecycle,
            rules,
            pre_overlay,
            async_transition: AsyncTransition {
                table_id: table,
                hand_id: post.hand_id,
                pre_call_seq: post.call_seq - 1,
                post_call_seq: post.call_seq,
                pre_state_root: pre_state,
                post_state_root: post_state,
                pre_lifecycle_root: hash_lifecycle_native(&pre_lifecycle, 3).unwrap(),
                post_lifecycle_root: hash_reveal_lifecycle_native(&post_lifecycle).unwrap(),
                pre_overlay_root,
                post_overlay_root,
                timeout_blocks: rules.reveal_timeout_blocks,
                circuit_id: check_round_advance_circuit_id(),
                manifest_digest: manifest,
            },
        };
        let overlay = derive_round_advance_overlay_public_inputs(&witness).unwrap();
        let parent = derive_check_round_advance_public_inputs(
            &witness,
            manifest,
            NativeField::from_u64(871),
        )
        .unwrap();
        (parent, overlay, witness)
    }

    fn call_fixture(
        short_all_in: bool,
    ) -> (
        CallRoundAdvancePublicInputs,
        CallRoundAdvanceOverlayPublicInputs,
        CallRoundAdvanceWitness,
    ) {
        let table = NativeField::from_u64(if short_all_in { 910 } else { 900 });
        let rules = BettingRules {
            table_id: table,
            max_players: 3,
            small_blind: 5,
            big_blind: 10,
            betting_timeout_blocks: 10,
            reveal_timeout_blocks: 20,
            rit_mode: 0,
            other_rules_root: NativeField::from_u64(901),
        };
        let mut seats = [empty_seat(); MAX_SEATS];
        for (index, seat) in seats.iter_mut().take(3).enumerate() {
            let actor = index == 2;
            *seat = SeatOpening {
                address_commitment: NativeField::from_u64(920 + index as u64),
                key_commitment: NativeField::from_u64(930 + index as u64),
                stack: if actor && short_all_in {
                    3
                } else if actor {
                    95
                } else {
                    90
                },
                bet: if actor { 5 } else { 10 },
                total_bet: if actor { 5 } else { 10 },
                pending_addon: 0,
                status: 2,
                folded: false,
                all_in: false,
                occupied: true,
            };
        }
        let pre = BettingGlobal {
            table_id: table,
            rules_root: hash_rules_native(&rules).unwrap(),
            hand_id: 14,
            call_seq: 40,
            street: 2,
            current_turn: 2,
            seat_capacity: 3,
            button: 1,
            acted_mask: 0b011,
            occupied_mask: 0b111,
            live_mask: 0b111,
            active_mask: 0b111,
            matched_mask: 0b011,
            dealt_mask: 0b111,
            deck_contributor_mask: 0b111,
            current_bet: 10,
            min_raise: 10,
            pot: 15,
            chip_pool: 300,
            reveal_phase: 0,
            community_cards_count: 0,
            cards_dealt: 6,
            runout_count: 1,
            shared_prefix_len: 0,
            second_board_cards_count: 0,
            other_global_root: NativeField::from_u64(940),
        };
        let pre_lifecycle = BettingLifecycle {
            table_id: table,
            hand_id: pre.hand_id,
            call_seq: pre.call_seq,
            street: pre.street,
            current_turn: pre.current_turn,
            deadline_subject: pre.current_turn,
            timeout_blocks: rules.betting_timeout_blocks,
            time_bank_root: NativeField::from_u64(950),
        };
        let pre_state = compose_state_root_native(
            hash_global_native(&pre).unwrap(),
            compute_full_seat_root_native(&seats, pre.seat_capacity).unwrap(),
            hash_bet_vector_native(pre.seat_capacity, &seats.map(|seat| seat.bet)).unwrap(),
        )
        .unwrap();
        let call_amount = if short_all_in { 3 } else { 5 };
        let mut post_seats = seats;
        post_seats[2].stack -= call_amount;
        post_seats[2].total_bet += call_amount;
        post_seats[2].all_in = short_all_in;
        post_seats[2].status = if short_all_in { 4 } else { 2 };
        for seat in post_seats.iter_mut().take(3) {
            seat.bet = 0;
        }
        let collected = if short_all_in { 28 } else { 30 };
        let mut post = pre;
        post.call_seq += 1;
        post.street = 3;
        post.current_turn = u8::MAX;
        post.acted_mask = 0b111;
        if short_all_in {
            post.active_mask = 0b011;
            post.matched_mask = 0b011;
        } else {
            post.matched_mask = 0b111;
        }
        post.current_bet = 0;
        post.min_raise = 0;
        post.pot += collected;
        post.reveal_phase = 3;
        post.community_cards_count = 3;
        post.cards_dealt = 9;
        let post_state = compose_state_root_native(
            hash_reveal_global_native(&post).unwrap(),
            compute_full_seat_root_native(&post_seats, post.seat_capacity).unwrap(),
            hash_bet_vector_native(post.seat_capacity, &[0; MAX_SEATS]).unwrap(),
        )
        .unwrap();
        let lineage = NativeField::from_u64(960);
        let pre_overlay = RoundOverlayState {
            opening_root: NativeField::from_u64(961),
            economic_state_root: pre_state,
            table_id: table,
            hand_id: pre.hand_id,
            action_index: 9,
            phase: 1,
            participant_mask: 0b111,
            shuffle_mask: 0b111,
            deck_lineage_root: lineage,
            reveal_schedule_root: round_deal_schedule_root_native(
                post.table_id,
                post.hand_id,
                post.deck_contributor_mask,
                NativeField::from_u64(961),
                lineage,
            )
            .unwrap(),
        };
        let pre_overlay_root = pre_overlay.digest(pre.seat_capacity).unwrap();
        let post_overlay = RoundOverlayState {
            economic_state_root: post_state,
            action_index: 10,
            phase: 2,
            ..pre_overlay
        };
        let post_overlay_root = post_overlay.digest(post.seat_capacity).unwrap();
        let post_lifecycle = RevealLifecycle {
            table_id: table,
            hand_id: post.hand_id,
            call_seq: post.call_seq,
            phase: post.street,
            action_index: post_overlay.action_index,
            timeout_blocks: rules.reveal_timeout_blocks,
            overlay_root: post_overlay_root,
        };
        let manifest = NativeField::from_u64(970);
        let witness = CallRoundAdvanceWitness {
            pre_global: pre,
            seats,
            pre_lifecycle,
            post_lifecycle,
            rules,
            pre_overlay,
            async_transition: AsyncTransition {
                table_id: table,
                hand_id: pre.hand_id,
                pre_call_seq: pre.call_seq,
                post_call_seq: post.call_seq,
                pre_state_root: pre_state,
                post_state_root: post_state,
                pre_lifecycle_root: hash_lifecycle_native(&pre_lifecycle, 3).unwrap(),
                post_lifecycle_root: hash_reveal_lifecycle_native(&post_lifecycle).unwrap(),
                pre_overlay_root,
                post_overlay_root,
                timeout_blocks: rules.reveal_timeout_blocks,
                circuit_id: call_round_advance_circuit_id(),
                manifest_digest: manifest,
            },
        };
        let overlay = derive_call_round_advance_overlay_public_inputs(&witness).unwrap();
        let parent =
            derive_call_round_advance_public_inputs(&witness, manifest, NativeField::from_u64(971))
                .unwrap();
        (parent, overlay, witness)
    }

    #[test]
    fn parent_and_overlay_bind_the_complete_round_boundary() {
        let (parent, overlay, witness) = fixture(false);
        validate_check_round_advance_native(&parent, &witness).unwrap();
        validate_round_advance_overlay_native(&overlay, &witness).unwrap();
        validate_round_advance_link(&parent, &overlay).unwrap();
        assert_eq!(parent.collected_bets, 60);
        assert_eq!(parent.post_street, 3);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_check_round_advance_assignment(&parent, &witness).0);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_round_advance_overlay_assignment(&overlay, &witness).0);
    }

    #[test]
    fn call_round_advance_atomically_debits_collects_and_enters_reveal() {
        let (parent, overlay, witness) = call_fixture(false);
        validate_call_round_advance_native(&parent, &witness).unwrap();
        validate_call_round_advance_overlay_native(&overlay, &witness).unwrap();
        validate_call_round_advance_link(&parent, &overlay).unwrap();
        assert_eq!(parent.call_amount, 5);
        assert_eq!(parent.collected_bets, 30);
        assert_eq!(parent.post_street, 3);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_call_round_advance_assignment(&parent, &witness).0);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_call_round_advance_overlay_assignment(&overlay, &witness).0);
    }

    #[test]
    fn call_round_advance_short_all_in_updates_masks_before_reveal() {
        let (parent, overlay, witness) = call_fixture(true);
        validate_call_round_advance_native(&parent, &witness).unwrap();
        validate_call_round_advance_overlay_native(&overlay, &witness).unwrap();
        assert_eq!(parent.call_amount, 3);
        assert_eq!(parent.collected_bets, 28);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_call_round_advance_assignment(&parent, &witness).0);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_call_round_advance_overlay_assignment(&overlay, &witness).0);
    }

    #[test]
    fn run_it_twice_activation_is_derived_in_both_relations() {
        let (parent, overlay, witness) = fixture(true);
        validate_check_round_advance_native(&parent, &witness).unwrap();
        validate_round_advance_overlay_native(&overlay, &witness).unwrap();
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_check_round_advance_assignment(&parent, &witness).0);
        #[cfg(feature = "r1cs-tests")]
        assert!(evaluate_round_advance_overlay_assignment(&overlay, &witness).0);
    }

    #[cfg(feature = "r1cs-tests")]
    #[test]
    fn public_and_opening_splices_fail_r1cs() {
        let (parent, overlay, witness) = fixture(false);

        let mut wrong_collection = parent.clone();
        wrong_collection.collected_bets += 1;
        assert!(!evaluate_check_round_advance_assignment(&wrong_collection, &witness).0);

        let mut wrong_child = parent.clone();
        wrong_child.overlay_nullifier += NativeField::from_u64(1);
        assert!(!evaluate_check_round_advance_assignment(&wrong_child, &witness).0);

        let mut wrong_overlay = overlay.clone();
        wrong_overlay.opening_root += NativeField::from_u64(1);
        assert!(!evaluate_round_advance_overlay_assignment(&wrong_overlay, &witness).0);

        let mut seat_splice = witness.clone();
        seat_splice.seats[1].address_commitment += NativeField::from_u64(1);
        assert!(!evaluate_check_round_advance_assignment(&parent, &seat_splice).0);

        let mut overlay_splice = witness.clone();
        overlay_splice.pre_overlay.action_index += 1;
        assert!(!evaluate_round_advance_overlay_assignment(&overlay, &overlay_splice).0);
    }

    #[test]
    fn parent_child_link_rejects_independent_statement_splice() {
        let (parent, mut overlay, _) = fixture(false);
        overlay.post_state_root += NativeField::from_u64(1);
        assert!(validate_round_advance_link(&parent, &overlay).is_err());
    }
}
