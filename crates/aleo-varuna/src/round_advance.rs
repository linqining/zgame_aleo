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
pub const ROUND_ADVANCE_OVERLAY_PUBLIC_INPUT_COUNT: usize = 19;
pub const CHECK_ROUND_ADVANCE_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.check-round-advance.incremental.async.v1";
pub const CHECK_ROUND_ADVANCE_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.check-round-advance.incremental.async.v1";
pub const ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN: &str =
    "zgame.aleo.poker.relation.round-advance-overlay.incremental.async.v1";
pub const ROUND_ADVANCE_OVERLAY_NULLIFIER_DOMAIN: &str =
    "zgame.aleo.poker.nullifier.round-advance-overlay.incremental.async.v1";
pub const ROUND_OVERLAY_STATE_DOMAIN: &str = "zgame.aleo.poker.round-overlay.state.incremental.v1";
pub const ROUND_REVEAL_SCHEDULE_DOMAIN: &str = "zgame.aleo.poker.round-overlay.reveal-schedule.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoundOverlayState {
    pub opening_root: NativeField,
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

pub fn round_advance_overlay_circuit_id() -> NativeField {
    ConsoleField::new_domain_separator(ROUND_ADVANCE_OVERLAY_CIRCUIT_ID_DOMAIN)
}

fn schedule_root_native(
    global: &BettingGlobal,
    lineage: NativeField,
) -> Result<NativeField, String> {
    hash_reveal_global_native(global)?;
    MainnetV0::hash_psd8(&[
        ConsoleField::new_domain_separator(ROUND_REVEAL_SCHEDULE_DOMAIN),
        global.table_id,
        NativeField::from_u32(global.hand_id),
        NativeField::from_u32(global.call_seq),
        NativeField::from_u8(global.street),
        NativeField::from_u16(global.dealt_mask),
        NativeField::from_u16(global.deck_contributor_mask),
        NativeField::from_u8(global.community_cards_count),
        NativeField::from_u8(global.runout_count),
        NativeField::from_u8(global.shared_prefix_len),
        NativeField::from_u8(global.second_board_cards_count),
        NativeField::from_u8(global.cards_dealt),
        lineage,
    ])
    .map_err(|error| error.to_string())
}

fn derive_round(
    witness: &RoundAdvanceWitness,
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
        || witness.pre_overlay.economic_state_root != pre_state
        || witness.pre_overlay.participant_mask != pre.deck_contributor_mask
        || witness.pre_overlay.reveal_schedule_root
            != schedule_root_native(&post, witness.pre_overlay.deck_lineage_root)?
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
    Ok((post, post_seats, collected, post_overlay))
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

pub fn derive_round_advance_overlay_public_inputs(
    witness: &RoundAdvanceWitness,
) -> Result<RoundAdvanceOverlayPublicInputs, String> {
    let (post, _, _, post_overlay) = derive_round(witness)?;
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
    let (post, _, collected, _) = derive_round(witness)?;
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

fn schedule_root_circuit(global: &CircuitBettingGlobal, lineage: CircuitField) -> CircuitField {
    E::hash_psd8(&[
        domain(ROUND_REVEAL_SCHEDULE_DOMAIN),
        global.table_id.clone(),
        global.hand_id.to_field(),
        global.call_seq.to_field(),
        global.street.to_field(),
        global.dealt_mask.to_field(),
        global.deck_contributor_mask.to_field(),
        global.community_cards_count.to_field(),
        global.runout_count.to_field(),
        global.shared_prefix_len.to_field(),
        global.second_board_cards_count.to_field(),
        global.cards_dealt.to_field(),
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
    assert_eq(pre_overlay_economic, pre_state.clone());
    assert_eq(
        participants.to_field(),
        pre.deck_contributor_mask.to_field(),
    );
    assert_eq(shuffle.to_field(), participants.to_field());
    assert_true(&constant(1).is_less_than(&mask_count(&participants)));
    assert_eq(
        schedule.clone(),
        schedule_root_circuit(&post, lineage.clone()),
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
            reveal_schedule_root: schedule_root_native(&post, lineage).unwrap(),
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
